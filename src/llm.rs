//! Direct OpenAI-compatible HTTP client for streaming chat completions and reasoning.

use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::sleep;
use tracing::{debug, warn};

/// Streaming delta events emitted while waiting for an LLM completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamDelta {
    Reasoning(String),
    Content(String),
}

/// Completed assistant reply split into reasoning and text content.
#[derive(Debug, Clone, Default)]
pub struct CompletionOutput {
    pub reasoning: String,
    pub content: String,
}

/// Chat message aligned with OpenAI `/chat/completions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: text.into(),
        }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: text.into(),
        }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: text.into(),
        }
    }
}

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    temperature: f32,
    stream: bool,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessageResponse,
}

#[derive(Debug, Deserialize)]
struct ChatMessageResponse {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StreamChunk {
    #[serde(default)]
    choices: Vec<StreamChoice>,
}

#[derive(Debug, Deserialize)]
struct StreamChoice {
    #[serde(default)]
    delta: StreamDeltaPayload,
}

#[derive(Debug, Default, Deserialize)]
struct StreamDeltaPayload {
    content: Option<String>,
    reasoning: Option<String>,
    reasoning_content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModelsListResponse {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
}

#[derive(Debug, Clone)]
pub struct LlmClient {
    http: Client,
    pub base_url: String,
    pub api_key: String,
    pub primary_model: String,
    pub fallback_models: Vec<String>,
    pub temperature: f32,
}

impl LlmClient {
    pub fn new(
        base_url: String,
        api_key: String,
        primary_model: String,
        fallback_models: Vec<String>,
        temperature: f32,
    ) -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .context("Failed building HTTP client")?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
            primary_model,
            fallback_models,
            temperature,
        })
    }

    /// Fetch available model IDs from a specific `base_url` and `api_key`.
    pub async fn list_models_for(&self, base_url: &str, api_key: &str) -> Result<Vec<String>> {
        let base = base_url.trim().trim_end_matches('/');
        let base = base.strip_suffix("/chat/completions").unwrap_or(base);
        let url = format!("{base}/models");

        let mut req = self.http.get(&url).timeout(Duration::from_secs(6));
        if !api_key.trim().is_empty() {
            req = req.bearer_auth(api_key.trim());
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("Failed connecting to {url}"))?;
        if !resp.status().is_success() {
            return Err(anyhow!("GET {url} returned HTTP {}", resp.status()));
        }
        let parsed: ModelsListResponse = resp.json().await.context("Invalid /models JSON")?;
        let mut ids: Vec<String> = parsed.data.into_iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    /// Execute chat completion with SSE streaming, transient retry, and fallback model chain.
    pub async fn complete_stream<F>(
        &self,
        messages: &[ChatMessage],
        mut on_delta: F,
    ) -> Result<(String, CompletionOutput)>
    where
        F: FnMut(StreamDelta),
    {
        let mut models = Vec::with_capacity(1 + self.fallback_models.len());
        models.push(self.primary_model.clone());
        for m in &self.fallback_models {
            if !models.contains(m) {
                models.push(m.clone());
            }
        }

        let mut last_err = anyhow!("No models configured");
        for model in models {
            for attempt in 0..2 {
                let mut emitted_any = false;
                let res = self
                    .call_stream_once(&model, messages, &mut |delta| {
                        emitted_any = true;
                        on_delta(delta);
                    })
                    .await;
                match res {
                    Ok(out) => return Ok((model, out)),
                    Err(err) => {
                        let msg_str = format!("{err:#}");
                        let retryable = !emitted_any
                            && (msg_str.contains("429")
                                || msg_str.contains("502")
                                || msg_str.contains("503")
                                || msg_str.contains("504")
                                || msg_str.contains("timed out"));
                        warn!(model = %model, url = %self.base_url, attempt, error = %msg_str, "LLM request failed");
                        last_err = err;
                        if retryable && attempt == 0 {
                            sleep(Duration::from_millis(600)).await;
                            continue;
                        }
                        if emitted_any {
                            return Err(last_err);
                        }
                        break;
                    }
                }
            }
        }
        Err(last_err)
    }

    async fn call_stream_once<F>(
        &self,
        model: &str,
        messages: &[ChatMessage],
        on_delta: &mut F,
    ) -> Result<CompletionOutput>
    where
        F: FnMut(StreamDelta),
    {
        let base = self.base_url.trim_end_matches('/');
        let url = if base.ends_with("/chat/completions") {
            base.to_string()
        } else {
            format!("{base}/chat/completions")
        };
        let body = ChatRequest {
            model,
            messages,
            temperature: self.temperature,
            stream: true,
        };

        debug!(url = %url, model = %model, "Sending streaming chat completion");
        let mut req = self.http.post(&url).json(&body);
        if !self.api_key.trim().is_empty() {
            req = req.bearer_auth(&self.api_key);
        }

        let mut resp = req
            .send()
            .await
            .with_context(|| format!("Failed connecting to {url} (model '{model}')"))?;
        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();

        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let preview: String = text.chars().take(300).collect();
            return Err(anyhow!("LLM HTTP {status}: {preview}"));
        }

        let mut acc = StreamAccumulator::default();

        if content_type.contains("application/json") {
            let text = resp.text().await.unwrap_or_default();
            let parsed: ChatResponse = serde_json::from_str(&text).with_context(|| {
                format!(
                    "Invalid LLM JSON response: {}",
                    &text.chars().take(300).collect::<String>()
                )
            })?;
            let msg = parsed
                .choices
                .into_iter()
                .next()
                .map(|c| c.message)
                .ok_or_else(|| anyhow!("LLM response contained no choices"))?;
            acc.push_non_stream_message(msg, on_delta);
            return Ok(acc.finish(on_delta));
        }

        let mut pending: Vec<u8> = Vec::new();
        let mut saw_sse_line = false;

        while let Some(chunk) = resp.chunk().await.context("Error reading LLM stream")? {
            pending.extend_from_slice(&chunk);
            while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = pending.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed.starts_with("data:") {
                    saw_sse_line = true;
                    acc.process_sse_data(
                        trimmed.trim_start_matches("data:").trim(),
                        on_delta,
                    );
                }
            }
        }

        if !pending.is_empty() {
            let tail = String::from_utf8_lossy(&pending).trim().to_string();
            if tail.starts_with("data:") {
                acc.process_sse_data(tail.trim_start_matches("data:").trim(), on_delta);
            } else if !saw_sse_line && tail.starts_with('{') {
                if let Ok(parsed) = serde_json::from_str::<ChatResponse>(&tail) {
                    if let Some(msg) = parsed.choices.into_iter().next().map(|c| c.message) {
                        acc.push_non_stream_message(msg, on_delta);
                    }
                }
            }
        }

        Ok(acc.finish(on_delta))
    }
}

#[derive(Default)]
struct StreamAccumulator {
    reasoning_buf: String,
    content_buf: String,
    think_splitter: ThinkTagSplitter,
}

impl StreamAccumulator {
    fn push_non_stream_message<F>(&mut self, msg: ChatMessageResponse, on_delta: &mut F)
    where
        F: FnMut(StreamDelta),
    {
        if let Some(r) = msg.reasoning.or(msg.reasoning_content) {
            if !r.is_empty() {
                self.reasoning_buf.push_str(&r);
                on_delta(StreamDelta::Reasoning(r));
            }
        }
        if let Some(c) = msg.content {
            if !c.is_empty() {
                self.push_content_chunk(&c, on_delta);
            }
        }
    }

    fn process_sse_data<F>(&mut self, data: &str, on_delta: &mut F)
    where
        F: FnMut(StreamDelta),
    {
        if data.is_empty() || data == "[DONE]" {
            return;
        }
        let Ok(chunk) = serde_json::from_str::<StreamChunk>(data) else {
            return;
        };
        for choice in chunk.choices {
            let d = choice.delta;
            if let Some(r) = d.reasoning.or(d.reasoning_content) {
                if !r.is_empty() {
                    self.reasoning_buf.push_str(&r);
                    on_delta(StreamDelta::Reasoning(r));
                }
            }
            if let Some(c) = d.content {
                if !c.is_empty() {
                    self.push_content_chunk(&c, on_delta);
                }
            }
        }
    }

    fn push_content_chunk<F>(&mut self, chunk: &str, on_delta: &mut F)
    where
        F: FnMut(StreamDelta),
    {
        self.think_splitter.push(chunk, &mut |delta| {
            match &delta {
                StreamDelta::Reasoning(r) => self.reasoning_buf.push_str(r),
                StreamDelta::Content(c) => self.content_buf.push_str(c),
            }
            on_delta(delta);
        });
    }

    fn finish<F>(mut self, on_delta: &mut F) -> CompletionOutput
    where
        F: FnMut(StreamDelta),
    {
        self.think_splitter.flush(&mut |delta| {
            match &delta {
                StreamDelta::Reasoning(r) => self.reasoning_buf.push_str(r),
                StreamDelta::Content(c) => self.content_buf.push_str(c),
            }
            on_delta(delta);
        });
        CompletionOutput {
            reasoning: self.reasoning_buf,
            content: self.content_buf,
        }
    }
}

/// Incrementally splits `<think>...</think>` blocks embedded inside `delta.content`
/// into `StreamDelta::Reasoning` and `StreamDelta::Content`.
#[derive(Default)]
struct ThinkTagSplitter {
    in_think: bool,
    trim_leading_newlines: bool,
    pending: String,
}

impl ThinkTagSplitter {
    const OPEN_TAG: &'static str = "<think>";
    const CLOSE_TAG: &'static str = "</think>";

    fn push<F>(&mut self, chunk: &str, on_delta: &mut F)
    where
        F: FnMut(StreamDelta),
    {
        self.pending.push_str(chunk);
        loop {
            if self.pending.is_empty() {
                break;
            }
            if self.in_think {
                if let Some(idx) = self.pending.find(Self::CLOSE_TAG) {
                    let thought = &self.pending[..idx];
                    if !thought.is_empty() {
                        on_delta(StreamDelta::Reasoning(thought.to_string()));
                    }
                    let rest = self.pending[idx + Self::CLOSE_TAG.len()..].to_string();
                    self.pending = rest;
                    self.in_think = false;
                    self.trim_leading_newlines = true;
                } else {
                    let keep = trailing_tag_prefix_len(&self.pending, Self::CLOSE_TAG);
                    let emit_len = self.pending.len() - keep;
                    if emit_len > 0 {
                        let thought = self.pending[..emit_len].to_string();
                        self.pending.drain(..emit_len);
                        on_delta(StreamDelta::Reasoning(thought));
                    }
                    break;
                }
            } else {
                if self.trim_leading_newlines {
                    let trimmed = self.pending.trim_start_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        self.pending.clear();
                        break;
                    }
                    if trimmed.len() != self.pending.len() {
                        self.pending = trimmed.to_string();
                    }
                    self.trim_leading_newlines = false;
                }
                if let Some(idx) = self.pending.find(Self::OPEN_TAG) {
                    let text = &self.pending[..idx];
                    if !text.is_empty() {
                        on_delta(StreamDelta::Content(text.to_string()));
                    }
                    let rest = self.pending[idx + Self::OPEN_TAG.len()..].to_string();
                    self.pending = rest;
                    self.in_think = true;
                } else {
                    let keep = trailing_tag_prefix_len(&self.pending, Self::OPEN_TAG);
                    let emit_len = self.pending.len() - keep;
                    if emit_len > 0 {
                        let text = self.pending[..emit_len].to_string();
                        self.pending.drain(..emit_len);
                        on_delta(StreamDelta::Content(text));
                    }
                    break;
                }
            }
        }
    }

    fn flush<F>(&mut self, on_delta: &mut F)
    where
        F: FnMut(StreamDelta),
    {
        if self.pending.is_empty() {
            return;
        }
        let tail = std::mem::take(&mut self.pending);
        if self.in_think {
            on_delta(StreamDelta::Reasoning(tail));
        } else {
            let emitted = if self.trim_leading_newlines {
                tail.trim_start_matches(['\r', '\n']).to_string()
            } else {
                tail
            };
            if !emitted.is_empty() {
                on_delta(StreamDelta::Content(emitted));
            }
        }
    }
}

fn trailing_tag_prefix_len(text: &str, tag: &str) -> usize {
    let max_check = tag.len().saturating_sub(1).min(text.len());
    for len in (1..=max_check).rev() {
        let start = text.len() - len;
        if text.is_char_boundary(start) && text[start..] == tag[..len] {
            return len;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_reasoning_and_content_deltas() {
        let mut acc = StreamAccumulator::default();
        let mut events = Vec::new();

        let lines = [
            r#"{"choices":[{"delta":{"reasoning":"checking step 1 "}}]}"#,
            r#"{"choices":[{"delta":{"reasoning_content":"step 2"}}]}"#,
            r#"{"choices":[{"delta":{"content":"Hello "}}]}"#,
            r#"{"choices":[{"delta":{"content":"world"}}]}"#,
            "[DONE]",
        ];
        for l in lines {
            acc.process_sse_data(l, &mut |ev| events.push(ev));
        }
        let out = acc.finish(&mut |ev| events.push(ev));

        assert_eq!(out.reasoning, "checking step 1 step 2");
        assert_eq!(out.content, "Hello world");
        assert_eq!(
            events,
            vec![
                StreamDelta::Reasoning("checking step 1 ".to_string()),
                StreamDelta::Reasoning("step 2".to_string()),
                StreamDelta::Content("Hello ".to_string()),
                StreamDelta::Content("world".to_string()),
            ]
        );
    }

    #[test]
    fn extracts_split_think_tags_across_chunks() {
        let mut acc = StreamAccumulator::default();
        let mut events = Vec::new();

        let chunks = ["<thi", "nk>Plan first.", "</thi", "nk>\n\nFinal answer"];
        for c in chunks {
            acc.push_content_chunk(c, &mut |ev| events.push(ev));
        }
        let out = acc.finish(&mut |ev| events.push(ev));

        assert_eq!(out.reasoning, "Plan first.");
        assert_eq!(out.content, "Final answer");
    }
}

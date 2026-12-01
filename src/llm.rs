//! Direct OpenAI-compatible HTTP client with strict tool calls and model fallback.

use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::time::sleep;
use tracing::{debug, warn};

/// Streaming delta events emitted while waiting for an LLM completion.
#[derive(Debug, Clone)]
pub enum StreamDelta {
    Reasoning(String),
    Content(String),
}

/// Chat message aligned with OpenAI `/chat/completions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: Some(text.into()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: Some(text.into()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: Some(text.into()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }

    pub fn tool_result(tool_call_id: impl Into<String>, name: impl Into<String>, output: impl Into<String>) -> Self {
        Self {
            role: "tool".to_string(),
            content: Some(output.into()),
            tool_calls: None,
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    #[serde(rename = "type")]
    pub kind: String,
    pub function: ToolFunctionDef,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolFunctionDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "default_fn_type")]
    pub kind: String,
    pub function: ToolFunctionCall,
}

fn default_fn_type() -> String {
    "function".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolFunctionCall {
    pub name: String,
    #[serde(default)]
    pub arguments: String,
}

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    temperature: f32,
    stream: bool,
    #[serde(skip_serializing_if = "<[ToolDefinition]>::is_empty")]
    tools: &'a [ToolDefinition],
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<&'a str>,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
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
    tool_calls: Option<Vec<StreamToolCallDelta>>,
}

#[derive(Debug, Deserialize)]
struct StreamToolCallDelta {
    #[serde(default)]
    index: usize,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    function: Option<StreamToolFnDelta>,
}

#[derive(Debug, Deserialize)]
struct StreamToolFnDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Default)]
struct ToolCallAcc {
    id: String,
    kind: String,
    name: String,
    arguments: String,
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
            .timeout(Duration::from_secs(90))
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

    /// Execute non-streaming completion (delegates to streaming endpoint with no-op callback).
    #[allow(dead_code)]
    pub async fn complete(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
    ) -> Result<(String, ChatMessage)> {
        self.complete_stream(messages, tools, |_| {}).await
    }

    /// Execute chat completion with SSE streaming, transient retry, and fallback model chain.
    pub async fn complete_stream<F>(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
        mut on_delta: F,
    ) -> Result<(String, ChatMessage)>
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
                match self
                    .call_stream_once(&model, messages, tools, &mut on_delta)
                    .await
                {
                    Ok(msg) => return Ok((model, msg)),
                    Err(err) => {
                        let msg_str = format!("{err:#}");
                        let retryable = msg_str.contains("429")
                            || msg_str.contains("502")
                            || msg_str.contains("503")
                            || msg_str.contains("504")
                            || msg_str.contains("timed out");
                        warn!(model = %model, url = %self.base_url, attempt, error = %msg_str, "LLM request failed");
                        last_err = err;
                        if retryable && attempt == 0 {
                            sleep(Duration::from_millis(600)).await;
                            continue;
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
        tools: &[ToolDefinition],
        on_delta: &mut F,
    ) -> Result<ChatMessage>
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
            tools,
            tool_choice: if tools.is_empty() { None } else { Some("auto") },
        };

        debug!(url = %url, model = %model, tool_count = tools.len(), "Sending streaming chat completion");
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

        // Handle non-SSE JSON fallback gracefully (e.g. mocks or non-streaming proxies).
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
            if let Some(c) = &msg.content {
                if !c.is_empty() {
                    on_delta(StreamDelta::Content(c.clone()));
                }
            }
            return Ok(msg);
        }

        let mut content_buf = String::new();
        let mut tool_acc: BTreeMap<usize, ToolCallAcc> = BTreeMap::new();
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
                    process_sse_data(
                        trimmed.trim_start_matches("data:").trim(),
                        &mut content_buf,
                        &mut tool_acc,
                        on_delta,
                    );
                }
            }
        }

        // Flush trailing bytes if server closed without trailing newline (or sent raw JSON without header).
        if !pending.is_empty() {
            let tail = String::from_utf8_lossy(&pending).trim().to_string();
            if tail.starts_with("data:") {
                process_sse_data(
                    tail.trim_start_matches("data:").trim(),
                    &mut content_buf,
                    &mut tool_acc,
                    on_delta,
                );
            } else if !saw_sse_line && tail.starts_with('{') {
                if let Ok(parsed) = serde_json::from_str::<ChatResponse>(&tail) {
                    if let Some(msg) = parsed.choices.into_iter().next().map(|c| c.message) {
                        if let Some(c) = &msg.content {
                            if !c.is_empty() {
                                on_delta(StreamDelta::Content(c.clone()));
                            }
                        }
                        return Ok(msg);
                    }
                }
            }
        }

        let tool_calls = if tool_acc.is_empty() {
            None
        } else {
            Some(
                tool_acc
                    .into_values()
                    .map(|acc| ToolCall {
                        id: acc.id,
                        kind: if acc.kind.is_empty() {
                            "function".to_string()
                        } else {
                            acc.kind
                        },
                        function: ToolFunctionCall {
                            name: acc.name,
                            arguments: acc.arguments,
                        },
                    })
                    .collect(),
            )
        };

        Ok(ChatMessage {
            role: "assistant".to_string(),
            content: if content_buf.is_empty() {
                None
            } else {
                Some(content_buf)
            },
            tool_calls,
            tool_call_id: None,
            name: None,
        })
    }
}

fn process_sse_data<F>(
    data: &str,
    content_buf: &mut String,
    tool_acc: &mut BTreeMap<usize, ToolCallAcc>,
    on_delta: &mut F,
) where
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
                on_delta(StreamDelta::Reasoning(r));
            }
        }
        if let Some(c) = d.content {
            if !c.is_empty() {
                content_buf.push_str(&c);
                on_delta(StreamDelta::Content(c));
            }
        }
        if let Some(tc_deltas) = d.tool_calls {
            for tc in tc_deltas {
                let entry = tool_acc.entry(tc.index).or_default();
                if let Some(id) = tc.id {
                    if !id.is_empty() {
                        entry.id = id;
                    }
                }
                if let Some(kind) = tc.kind {
                    if !kind.is_empty() {
                        entry.kind = kind;
                    }
                }
                if let Some(f) = tc.function {
                    if let Some(n) = f.name {
                        entry.name.push_str(&n);
                    }
                    if let Some(a) = f.arguments {
                        entry.arguments.push_str(&a);
                    }
                }
            }
        }
    }
}

/// Parse tool call JSON arguments cleanly, including double-encoded string payloads.
pub fn parse_tool_arguments(raw: &str) -> Result<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(serde_json::json!({}));
    }
    let val: Value = serde_json::from_str(trimmed)
        .with_context(|| format!("Arguments are not valid JSON: {trimmed}"))?;
    match val {
        Value::String(inner) => {
            let inner_val: Value = serde_json::from_str(inner.trim())
                .context("Double-encoded arguments string is not valid JSON")?;
            Ok(inner_val)
        }
        other => Ok(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_normal_and_double_encoded_tool_args() {
        let a = parse_tool_arguments(r#"{"path":"README.md"}"#).unwrap();
        assert_eq!(a["path"], "README.md");

        let b = parse_tool_arguments(r#""{\"query\":\"rust\"}""#).unwrap();
        assert_eq!(b["query"], "rust");

        let c = parse_tool_arguments("   ").unwrap();
        assert!(c.is_object());
    }

    #[test]
    fn assembles_sse_content_and_tool_call_deltas() {
        let mut content = String::new();
        let mut tools = BTreeMap::new();
        let mut streamed = Vec::new();

        let lines = [
            r#"{"choices":[{"delta":{"reasoning":"checking..."}}]}"#,
            r#"{"choices":[{"delta":{"content":"Hello "}}]}"#,
            r#"{"choices":[{"delta":{"content":"world"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"read_"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"file","arguments":"{\"path\":\"a.txt\"}"}}]}}]}"#,
            "[DONE]",
        ];
        for l in lines {
            process_sse_data(l, &mut content, &mut tools, &mut |ev| {
                if let StreamDelta::Content(s) = ev {
                    streamed.push(s);
                }
            });
        }
        assert_eq!(content, "Hello world");
        assert_eq!(streamed, vec!["Hello ", "world"]);
        assert_eq!(tools[&0].name, "read_file");
        assert_eq!(tools[&0].arguments, r#"{"path":"a.txt"}"#);
    }
}

//! Direct OpenAI-compatible HTTP client for streaming chat completions, vision, and STT.

use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::sleep;
use tracing::{debug, warn};

/// Streaming delta events emitted while waiting for an LLM completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamDelta {
    Reasoning(String),
    Content(String),
}

/// OpenAI function-calling tool schema entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// Model-emitted tool invocation (`id`, `name`, JSON `arguments`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// Completed assistant reply split into reasoning, text content, and tool calls.
#[derive(Debug, Clone, Default)]
pub struct CompletionOutput {
    pub reasoning: String,
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
}

/// Chat message aligned with OpenAI `/chat/completions`, optionally carrying images, tool calls, or tool results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: text.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: text.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    #[allow(dead_code)]
    pub fn user_with_images(text: impl Into<String>, images: Vec<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: text.into(),
            images,
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: text.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    pub fn assistant_tool_calls(text: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: text.into(),
            images: Vec::new(),
            tool_calls,
            tool_call_id: None,
            name: None,
        }
    }

    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }

    pub fn has_images(&self) -> bool {
        !self.images.is_empty()
    }

    /// Returns a copy with raw image payloads removed while preserving a brief marker if text was empty.
    pub fn without_images(&self) -> Self {
        if self.images.is_empty() {
            return self.clone();
        }
        let content = if self.content.trim().is_empty() {
            "[Image attached earlier]".to_string()
        } else {
            self.content.clone()
        };
        Self {
            role: self.role.clone(),
            content,
            images: Vec::new(),
            tool_calls: self.tool_calls.clone(),
            tool_call_id: self.tool_call_id.clone(),
            name: self.name.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
struct WireChatMessage<'a> {
    role: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<WireContent<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tool_calls: Vec<WireToolCall<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
}

#[derive(Debug, Serialize)]
struct WireToolCall<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    kind: &'static str,
    function: WireToolFunctionCall<'a>,
}

#[derive(Debug, Serialize)]
struct WireToolFunctionCall<'a> {
    name: &'a str,
    arguments: &'a str,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum WireContent<'a> {
    Text(&'a str),
    Parts(Vec<WirePart<'a>>),
}

#[derive(Debug, Serialize)]
#[serde(tag = "type")]
enum WirePart<'a> {
    #[serde(rename = "text")]
    Text { text: &'a str },
    #[serde(rename = "image_url")]
    ImageUrl { image_url: WireImageUrl<'a> },
}

#[derive(Debug, Serialize)]
struct WireImageUrl<'a> {
    url: &'a str,
}

impl<'a> From<&'a ChatMessage> for WireChatMessage<'a> {
    fn from(msg: &'a ChatMessage) -> Self {
        let tool_calls = msg
            .tool_calls
            .iter()
            .map(|tc| WireToolCall {
                id: &tc.id,
                kind: "function",
                function: WireToolFunctionCall {
                    name: &tc.name,
                    arguments: &tc.arguments,
                },
            })
            .collect::<Vec<_>>();

        if msg.images.is_empty() {
            let content = if msg.role == "assistant" && !tool_calls.is_empty() && msg.content.is_empty() {
                None
            } else {
                Some(WireContent::Text(&msg.content))
            };
            return Self {
                role: &msg.role,
                content,
                tool_calls,
                tool_call_id: msg.tool_call_id.as_deref(),
                name: msg.name.as_deref(),
            };
        }
        let mut parts = Vec::with_capacity(msg.images.len() + 1);
        if !msg.content.trim().is_empty() {
            parts.push(WirePart::Text { text: &msg.content });
        }
        for url in &msg.images {
            parts.push(WirePart::ImageUrl {
                image_url: WireImageUrl { url },
            });
        }
        Self {
            role: &msg.role,
            content: Some(WireContent::Parts(parts)),
            tool_calls,
            tool_call_id: msg.tool_call_id.as_deref(),
            name: msg.name.as_deref(),
        }
    }
}

#[derive(Debug, Serialize)]
struct WireToolDef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    function: WireToolFnDef<'a>,
}

#[derive(Debug, Serialize)]
struct WireToolFnDef<'a> {
    name: &'a str,
    description: &'a str,
    parameters: &'a Value,
}

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<WireChatMessage<'a>>,
    temperature: f32,
    stream: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<WireToolDef<'a>>,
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
    #[serde(default)]
    tool_calls: Option<Vec<ResponseToolCall>>,
}

#[derive(Debug, Deserialize)]
struct ResponseToolCall {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<ResponseToolFunction>,
}

#[derive(Debug, Deserialize)]
struct ResponseToolFunction {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<Value>,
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

#[derive(Debug, Default, Deserialize)]
struct StreamToolCallDelta {
    #[serde(default)]
    index: usize,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<StreamToolCallFunctionDelta>,
}

#[derive(Debug, Default, Deserialize)]
struct StreamToolCallFunctionDelta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelCapabilities {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ModelsDiscovery {
    pub models: Vec<String>,
    pub capabilities: HashMap<String, ModelCapabilities>,
}

#[derive(Debug, Deserialize)]
struct ModelsListResponse {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
    #[serde(default)]
    architecture: Option<ModelArchitecture>,
}

#[derive(Debug, Deserialize)]
struct ModelArchitecture {
    #[serde(default)]
    input_modalities: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct OllamaShowResponse {
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    projector_info: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct TranscriptionResponse {
    #[serde(default)]
    text: String,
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

    /// Clone this client pointing at a different base URL, API key, and model chain while sharing the HTTP pool.
    pub fn with_target(
        &self,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        primary_model: impl Into<String>,
        fallback_models: Vec<String>,
    ) -> Self {
        Self {
            http: self.http.clone(),
            base_url: base_url.into().trim().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            primary_model: primary_model.into(),
            fallback_models,
            temperature: self.temperature,
        }
    }

    /// Fetch available model IDs from a specific `base_url` and `api_key`.
    #[allow(dead_code)]
    pub async fn list_models_for(&self, base_url: &str, api_key: &str) -> Result<Vec<String>> {
        Ok(self.discover_models_for(base_url, api_key).await?.models)
    }

    /// Fetch available model IDs plus detected input modality capabilities (OpenRouter `input_modalities` or Ollama `/api/show`).
    pub async fn discover_models_for(
        &self,
        base_url: &str,
        api_key: &str,
    ) -> Result<ModelsDiscovery> {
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

        let mut ids: Vec<String> = Vec::with_capacity(parsed.data.len());
        let mut capabilities: HashMap<String, ModelCapabilities> = HashMap::new();
        for entry in parsed.data {
            if let Some(arch) = entry.architecture {
                if let Some(mods) = arch.input_modalities {
                    let vision = mods.iter().any(|m| m.eq_ignore_ascii_case("image"));
                    let audio = mods.iter().any(|m| m.eq_ignore_ascii_case("audio"));
                    capabilities.insert(
                        entry.id.clone(),
                        ModelCapabilities {
                            vision: Some(vision),
                            audio: Some(audio),
                        },
                    );
                }
            }
            ids.push(entry.id);
        }
        ids.sort();
        ids.dedup();

        if capabilities.is_empty() && is_local_endpoint(base) && !ids.is_empty() {
            self.enrich_ollama_capabilities(base, &ids, &mut capabilities)
                .await;
        }

        Ok(ModelsDiscovery {
            models: ids,
            capabilities,
        })
    }

    async fn enrich_ollama_capabilities(
        &self,
        base: &str,
        model_ids: &[String],
        capabilities: &mut HashMap<String, ModelCapabilities>,
    ) {
        let root = base.strip_suffix("/v1").unwrap_or(base);
        let version_url = format!("{root}/api/version");
        let Ok(ver_resp) = self
            .http
            .get(&version_url)
            .timeout(Duration::from_millis(800))
            .send()
            .await
        else {
            return;
        };
        if !ver_resp.status().is_success() {
            return;
        }

        let show_url = format!("{root}/api/show");
        let mut set = JoinSet::new();
        for id in model_ids.iter().take(32).cloned() {
            let http = self.http.clone();
            let endpoint = show_url.clone();
            set.spawn(async move {
                let resp = http
                    .post(&endpoint)
                    .timeout(Duration::from_secs(2))
                    .json(&serde_json::json!({ "model": id }))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let parsed: OllamaShowResponse = resp.json().await.ok()?;
                let vision = if !parsed.capabilities.is_empty() {
                    Some(parsed.capabilities.iter().any(|c| c.eq_ignore_ascii_case("vision")))
                } else if parsed.projector_info.is_some() {
                    Some(true)
                } else {
                    None
                };
                vision.map(|v| (id, ModelCapabilities { vision: Some(v), audio: None }))
            });
        }

        while let Some(res) = set.join_next().await {
            if let Ok(Some((id, caps))) = res {
                capabilities.insert(id, caps);
            }
        }
    }

    /// Transcribe an audio file via an OpenAI-compatible `/audio/transcriptions` endpoint.
    pub async fn transcribe_audio(
        &self,
        base_url: &str,
        api_key: &str,
        model: &str,
        audio_bytes: Vec<u8>,
        filename: &str,
        mime_type: &str,
    ) -> Result<String> {
        let model = model.trim();
        if model.is_empty() {
            return Err(anyhow!("Voice model is not configured"));
        }
        let base = base_url.trim().trim_end_matches('/');
        let base = base.strip_suffix("/chat/completions").unwrap_or(base);
        let url = if base.ends_with("/audio/transcriptions") {
            base.to_string()
        } else {
            format!("{base}/audio/transcriptions")
        };

        let (clean_mime, clean_filename) = normalize_audio_upload(filename, mime_type);
        let mut part = reqwest::multipart::Part::bytes(audio_bytes).file_name(clean_filename);
        if !clean_mime.is_empty() {
            part = part
                .mime_str(&clean_mime)
                .with_context(|| format!("Invalid audio MIME type '{clean_mime}'"))?;
        }
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("model", model.to_string());

        debug!(url = %url, model = %model, "Sending audio transcription request");
        let mut req = self.http.post(&url).multipart(form);
        if !api_key.trim().is_empty() {
            req = req.bearer_auth(api_key.trim());
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("Failed connecting to {url} (voice model '{model}')"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let preview: String = text.chars().take(300).collect();
            return Err(anyhow!("Transcription HTTP {status}: {preview}"));
        }

        if let Ok(parsed) = serde_json::from_str::<TranscriptionResponse>(&text) {
            return Ok(parsed.text.trim().to_string());
        }
        Ok(text.trim().to_string())
    }

    /// Execute chat completion with SSE streaming, transient retry, and fallback model chain.
    pub async fn complete_stream<F>(
        &self,
        messages: &[ChatMessage],
        on_delta: F,
    ) -> Result<(String, CompletionOutput)>
    where
        F: FnMut(StreamDelta),
    {
        self.complete_stream_with_tools(messages, &[], on_delta).await
    }

    /// Execute chat completion with optional tool definitions and SSE streaming.
    pub async fn complete_stream_with_tools<F>(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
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
                    .call_stream_once(&model, messages, tools, &mut |delta| {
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
        tools: &[ToolDefinition],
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
        let wire_tools = tools
            .iter()
            .map(|t| WireToolDef {
                kind: "function",
                function: WireToolFnDef {
                    name: &t.name,
                    description: &t.description,
                    parameters: &t.parameters,
                },
            })
            .collect();
        let body = ChatRequest {
            model,
            messages: messages.iter().map(WireChatMessage::from).collect(),
            temperature: self.temperature,
            stream: true,
            tools: wire_tools,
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
                    text.chars().take(300).collect::<String>()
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
struct ToolCallBuilder {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Default)]
struct StreamAccumulator {
    reasoning_buf: String,
    content_buf: String,
    tool_calls: BTreeMap<usize, ToolCallBuilder>,
    think_splitter: ThinkTagSplitter,
}

fn value_to_arg_string(val: Option<Value>) -> String {
    match val {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s,
        Some(other) => other.to_string(),
    }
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
        if let Some(calls) = msg.tool_calls {
            for (idx, tc) in calls.into_iter().enumerate() {
                let name = tc.function.as_ref().and_then(|f| f.name.clone()).unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let id = tc.id.unwrap_or_else(|| format!("call_{}", idx + 1));
                let arguments = value_to_arg_string(tc.function.and_then(|f| f.arguments));
                self.tool_calls.insert(
                    idx,
                    ToolCallBuilder {
                        id,
                        name,
                        arguments: if arguments.trim().is_empty() {
                            "{}".to_string()
                        } else {
                            arguments
                        },
                    },
                );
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
            if let Some(tc_deltas) = d.tool_calls {
                for tcd in tc_deltas {
                    let entry = self.tool_calls.entry(tcd.index).or_default();
                    if let Some(id) = tcd.id {
                        if !id.is_empty() {
                            entry.id = id;
                        }
                    }
                    if let Some(fn_delta) = tcd.function {
                        if let Some(name) = fn_delta.name {
                            entry.name.push_str(&name);
                        }
                        let chunk_args = value_to_arg_string(fn_delta.arguments);
                        if !chunk_args.is_empty() {
                            entry.arguments.push_str(&chunk_args);
                        }
                    }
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
        let tool_calls = self
            .tool_calls
            .into_iter()
            .filter_map(|(idx, b)| {
                if b.name.trim().is_empty() {
                    return None;
                }
                let id = if b.id.trim().is_empty() {
                    format!("call_{}", idx + 1)
                } else {
                    b.id
                };
                let arguments = if b.arguments.trim().is_empty() {
                    "{}".to_string()
                } else {
                    b.arguments
                };
                Some(ToolCall {
                    id,
                    name: b.name,
                    arguments,
                })
            })
            .collect();
        CompletionOutput {
            reasoning: self.reasoning_buf,
            content: self.content_buf,
            tool_calls,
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

fn is_local_endpoint(base_url: &str) -> bool {
    let lower = base_url.to_ascii_lowercase();
    lower.contains("127.0.0.1")
        || lower.contains("localhost")
        || lower.contains("[::1]")
        || lower.contains(":11434")
}

fn normalize_audio_upload(filename: &str, mime_type: &str) -> (String, String) {
    let base_mime = mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ext = match base_mime.as_str() {
        "audio/webm" | "video/webm" => "webm",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/wav" | "audio/wave" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        _ => "webm",
    };

    let clean_name = filename.trim();
    let final_name = if clean_name.is_empty() {
        format!("recording.{ext}")
    } else if clean_name.contains('.') {
        clean_name.to_string()
    } else {
        format!("{clean_name}.{ext}")
    };

    let final_mime = if base_mime.is_empty() {
        format!("audio/{ext}")
    } else if base_mime == "audio/x-m4a" || base_mime == "audio/m4a" {
        "audio/mp4".to_string()
    } else {
        base_mime
    };
    (final_mime, final_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::Multipart,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;
    use tokio::net::TcpListener;

    #[test]
    fn serializes_text_and_multimodal_wire_messages() {
        let text_msg = ChatMessage::user("hello");
        let text_json = serde_json::to_value(WireChatMessage::from(&text_msg)).unwrap();
        assert_eq!(text_json, json!({ "role": "user", "content": "hello" }));

        let img_msg = ChatMessage::user_with_images(
            "describe this",
            vec!["data:image/png;base64,AAAA".to_string()],
        );
        let img_json = serde_json::to_value(WireChatMessage::from(&img_msg)).unwrap();
        assert_eq!(
            img_json,
            json!({
                "role": "user",
                "content": [
                    { "type": "text", "text": "describe this" },
                    { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } }
                ]
            })
        );
    }

    #[test]
    fn normalizes_audio_mime_codecs_suffix_and_extension() {
        let (mime, name) = normalize_audio_upload("", "audio/webm;codecs=opus");
        assert_eq!(mime, "audio/webm");
        assert_eq!(name, "recording.webm");

        let (mime2, name2) = normalize_audio_upload("clip", "audio/mp4");
        assert_eq!(mime2, "audio/mp4");
        assert_eq!(name2, "clip.m4a");
    }

    #[tokio::test]
    async fn discovers_openrouter_and_ollama_capabilities() {
        let openrouter_app = Router::new().route(
            "/v1/models",
            get(|| async {
                Json(json!({
                    "data": [
                        { "id": "text-only", "architecture": { "input_modalities": ["text"] } },
                        { "id": "vision-one", "architecture": { "input_modalities": ["text", "image"] } }
                    ]
                }))
            }),
        );
        let or_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let or_addr = or_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(or_listener, openrouter_app).await.unwrap();
        });

        let client = LlmClient::new(
            format!("http://{or_addr}/v1"),
            String::new(),
            "text-only".to_string(),
            vec![],
            0.2,
        )
        .unwrap();
        let or_disc = client
            .discover_models_for(&format!("http://{or_addr}/v1"), "")
            .await
            .unwrap();
        assert_eq!(or_disc.capabilities["text-only"].vision, Some(false));
        assert_eq!(or_disc.capabilities["vision-one"].vision, Some(true));

        let ollama_app = Router::new()
            .route(
                "/v1/models",
                get(|| async {
                    Json(json!({
                        "data": [
                            { "id": "llama3.2" },
                            { "id": "qwen2.5vl:7b" }
                        ]
                    }))
                }),
            )
            .route("/api/version", get(|| async { Json(json!({ "version": "0.6.0" })) }))
            .route(
                "/api/show",
                post(|Json(body): Json<serde_json::Value>| async move {
                    let model = body["model"].as_str().unwrap_or("");
                    if model.contains("vl") {
                        Json(json!({ "capabilities": ["completion", "vision"] }))
                    } else {
                        Json(json!({ "capabilities": ["completion"] }))
                    }
                }),
            );
        let ol_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ol_addr = ol_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(ol_listener, ollama_app).await.unwrap();
        });

        let ol_disc = client
            .discover_models_for(&format!("http://{ol_addr}/v1"), "")
            .await
            .unwrap();
        assert_eq!(ol_disc.capabilities["llama3.2"].vision, Some(false));
        assert_eq!(ol_disc.capabilities["qwen2.5vl:7b"].vision, Some(true));
    }

    #[tokio::test]
    async fn posts_multipart_audio_to_transcriptions_endpoint() {
        let app = Router::new().route(
            "/v1/audio/transcriptions",
            post(|mut mp: Multipart| async move {
                let mut got_model = String::new();
                let mut got_bytes = Vec::new();
                while let Some(field) = mp.next_field().await.unwrap() {
                    let name = field.name().unwrap_or("").to_string();
                    if name == "model" {
                        got_model = field.text().await.unwrap();
                    } else if name == "file" {
                        got_bytes = field.bytes().await.unwrap().to_vec();
                    }
                }
                assert_eq!(got_model, "whisper-large-v3-turbo");
                assert_eq!(got_bytes, b"fake-audio-bytes");
                Json(json!({ "text": "hello from microphone" }))
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = LlmClient::new(
            format!("http://{addr}/v1"),
            "test-key".to_string(),
            "text-model".to_string(),
            vec![],
            0.2,
        )
        .unwrap();
        let transcript = client
            .transcribe_audio(
                &format!("http://{addr}/v1"),
                "test-key",
                "whisper-large-v3-turbo",
                b"fake-audio-bytes".to_vec(),
                "",
                "audio/webm;codecs=opus",
            )
            .await
            .unwrap();
        assert_eq!(transcript, "hello from microphone");
    }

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

    #[test]
    fn merges_streamed_tool_calls_across_chunks() {
        let mut acc = StreamAccumulator::default();
        let mut events = Vec::new();
        let lines = [
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_abc","function":{"name":"read_file","arguments":"{\"path\":\"src"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"/main.rs\"}"}}]}}]}"#,
            "[DONE]",
        ];
        for l in lines {
            acc.process_sse_data(l, &mut |ev| events.push(ev));
        }
        let out = acc.finish(&mut |ev| events.push(ev));
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!(out.tool_calls[0].id, "call_abc");
        assert_eq!(out.tool_calls[0].name, "read_file");
        assert_eq!(out.tool_calls[0].arguments, "{\"path\":\"src/main.rs\"}");
    }
}

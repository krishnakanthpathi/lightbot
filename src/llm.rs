//! Direct OpenAI-compatible HTTP client with strict tool calls and model fallback.

use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio::time::sleep;
use tracing::{debug, warn};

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
            .timeout(Duration::from_secs(60))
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

    /// Execute chat completion with transient retry and fallback model chain.
    pub async fn complete(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
    ) -> Result<(String, ChatMessage)> {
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
                match self.call_once(&model, messages, tools).await {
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

    async fn call_once(
        &self,
        model: &str,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
    ) -> Result<ChatMessage> {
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
            tools,
            tool_choice: if tools.is_empty() { None } else { Some("auto") },
        };

        debug!(url = %url, model = %model, tool_count = tools.len(), "Sending chat completion");
        let mut req = self.http.post(&url).json(&body);
        if !self.api_key.trim().is_empty() {
            req = req.bearer_auth(&self.api_key);
        }

        let resp = req
            .send()
            .await
            .with_context(|| format!("Failed connecting to {url} (model '{model}')"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let preview: String = text.chars().take(300).collect();
            return Err(anyhow!("LLM HTTP {status}: {preview}"));
        }

        let parsed: ChatResponse = serde_json::from_str(&text)
            .with_context(|| format!("Invalid LLM JSON response: {}", &text.chars().take(300).collect::<String>()))?;
        parsed
            .choices
            .into_iter()
            .next()
            .map(|c| c.message)
            .ok_or_else(|| anyhow!("LLM response contained no choices"))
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
}

//! Minimal chat-only agent with live streaming reasoning, answer tokens, and session logs.

use crate::config::AppConfig;
use crate::llm::{ChatMessage, LlmClient, StreamDelta};
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use tokio::sync::{Mutex, RwLock};
use tracing::info;

const RESET_PHRASES: &[&str] = &[
    "/reset",
    "new chat",
    "reset context",
    "reset conversation",
    "clear context",
    "clear history",
    "new topic",
    "new session",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnRecord {
    pub timestamp: String,
    pub session_id: String,
    pub source: String,
    pub model: String,
    #[serde(default)]
    pub reasoning: String,
    pub user: String,
    pub assistant: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentReply {
    pub session_id: String,
    pub source: String,
    pub model: String,
    pub reasoning: String,
    pub output: String,
}

/// Partial settings payload used by the HTTP settings API.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SettingsPatch {
    pub preset: Option<String>,
    pub openai_base_url: Option<String>,
    pub openai_model: Option<String>,
    pub openai_api_key: Option<String>,
    pub fallback_models: Option<Vec<String>>,
    pub temperature: Option<f32>,
    pub history_turns: Option<usize>,
    pub system_prompt: Option<String>,
}

/// Live streaming events emitted during a chat completion.
#[derive(Debug, Clone)]
pub enum AgentEvent {
    Thinking { model: String },
    ReasoningDelta(String),
    TokenDelta(String),
}

/// Minimal chat agent orchestrating configuration, session history, and LLM streaming.
pub struct Agent {
    config: RwLock<AppConfig>,
    llm: RwLock<LlmClient>,
    sessions: Mutex<HashMap<String, Vec<ChatMessage>>>,
}

impl Agent {
    pub fn new(config: AppConfig, llm: LlmClient) -> Self {
        Self {
            config: RwLock::new(config),
            llm: RwLock::new(llm),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub async fn config_snapshot(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    pub async fn list_models(&self) -> Result<Vec<String>> {
        self.list_models_for(None, None).await
    }

    pub async fn list_models_for(
        &self,
        base_url: Option<&str>,
        api_key: Option<&str>,
    ) -> Result<Vec<String>> {
        let llm = self.llm.read().await.clone();
        let target_url = base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&llm.base_url);
        let target_key = match api_key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(k) => k,
            None if target_url.trim_end_matches('/') == llm.base_url.trim_end_matches('/') => {
                &llm.api_key
            }
            None => "",
        };
        llm.list_models_for(target_url, target_key).await
    }

    pub async fn update_llm_field(&self, key: &str, value: &str) -> Result<AppConfig> {
        let mut cfg = self.config.write().await;
        cfg.set_field(key, value)?;
        let updated = cfg.clone();
        drop(cfg);
        self.sync_llm(&updated).await?;
        Ok(updated)
    }

    pub async fn apply_preset(&self, preset: &str) -> Result<(String, AppConfig)> {
        let mut cfg = self.config.write().await;
        let desc = cfg.apply_preset(preset)?;
        let updated = cfg.clone();
        drop(cfg);
        self.sync_llm(&updated).await?;
        Ok((desc.to_string(), updated))
    }

    pub async fn apply_settings_patch(&self, patch: SettingsPatch) -> Result<AppConfig> {
        let mut cfg = self.config.write().await;
        if let Some(preset) = patch.preset.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            cfg.apply_preset(preset)?;
        }
        if let Some(url) = patch.openai_base_url {
            cfg.set_field("url", &url)?;
        }
        if let Some(model) = patch.openai_model {
            cfg.set_field("model", &model)?;
        }
        if let Some(key) = patch.openai_api_key {
            if !key.trim().is_empty() {
                cfg.set_field("key", &key)?;
            }
        }
        if let Some(fallbacks) = patch.fallback_models {
            cfg.fallback_models = fallbacks
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(temp) = patch.temperature {
            if !(0.0..=2.0).contains(&temp) {
                anyhow::bail!("temperature must be between 0.0 and 2.0");
            }
            cfg.temperature = temp;
        }
        if let Some(turns) = patch.history_turns {
            cfg.history_turns = turns;
        }
        if let Some(prompt) = patch.system_prompt {
            cfg.system_prompt = prompt;
        }
        cfg.save()?;
        let updated = cfg.clone();
        drop(cfg);
        self.sync_llm(&updated).await?;
        Ok(updated)
    }

    pub async fn save_config(&self) -> Result<PathBuf> {
        let cfg = self.config.read().await;
        cfg.save()
    }

    async fn sync_llm(&self, cfg: &AppConfig) -> Result<()> {
        let next = LlmClient::new(
            cfg.openai_base_url.clone(),
            cfg.openai_api_key.clone(),
            cfg.openai_model.clone(),
            cfg.fallback_models.clone(),
            cfg.temperature,
        )?;
        *self.llm.write().await = next;
        Ok(())
    }

    /// Clear short-term history for one session and remove its session log.
    pub async fn reset_session(&self, session_id: &str) {
        self.sessions.lock().await.remove(session_id);
        let path = self.session_path(session_id).await;
        let _ = fs::remove_file(path);
    }

    /// Stream one chat turn from an explicit conversation history (used by Vercel AI SDK endpoint).
    pub async fn stream_messages_with_events<F>(
        &self,
        conversation: Vec<ChatMessage>,
        mut on_event: F,
    ) -> Result<AgentReply>
    where
        F: FnMut(AgentEvent),
    {
        let cfg = self.config.read().await.clone();
        let llm = self.llm.read().await.clone();

        let mut messages = Vec::with_capacity(conversation.len() + 1);
        let has_system = conversation.iter().any(|m| m.role == "system");
        if !has_system && !cfg.system_prompt.trim().is_empty() {
            messages.push(ChatMessage::system(cfg.system_prompt.clone()));
        }
        if cfg.history_turns > 0 {
            let max_msgs = cfg.history_turns.saturating_mul(2);
            let skip = conversation.len().saturating_sub(max_msgs);
            messages.extend(conversation.into_iter().skip(skip));
        } else {
            messages.extend(conversation);
        }

        on_event(AgentEvent::Thinking {
            model: llm.primary_model.clone(),
        });

        let (used_model, out) = llm
            .complete_stream(&messages, |delta| match delta {
                StreamDelta::Reasoning(r) => on_event(AgentEvent::ReasoningDelta(r)),
                StreamDelta::Content(c) => on_event(AgentEvent::TokenDelta(c)),
            })
            .await?;

        Ok(AgentReply {
            session_id: "web".to_string(),
            source: "web".to_string(),
            model: used_model,
            reasoning: out.reasoning.trim().to_string(),
            output: out.content.trim().to_string(),
        })
    }

    /// Execute one user prompt inside `session_id` while streaming reasoning and text tokens.
    pub async fn run_with_events<F>(
        &self,
        session_id: &str,
        source: &str,
        prompt: &str,
        mut on_event: F,
    ) -> Result<AgentReply>
    where
        F: FnMut(AgentEvent),
    {
        let cfg = self.config.read().await.clone();
        let llm = self.llm.read().await.clone();

        let trimmed = prompt.trim();
        let lower = trimmed.to_lowercase();
        if RESET_PHRASES.contains(&lower.as_str()) {
            self.reset_session(session_id).await;
            let msg = "Conversation context cleared. Starting fresh.".to_string();
            on_event(AgentEvent::TokenDelta(msg.clone()));
            return Ok(AgentReply {
                session_id: session_id.to_string(),
                source: source.to_string(),
                model: llm.primary_model.clone(),
                reasoning: String::new(),
                output: msg,
            });
        }

        let history = self.load_or_get_history(session_id, &cfg).await;
        let mut messages = Vec::with_capacity(2 + history.len());
        if !cfg.system_prompt.trim().is_empty() {
            messages.push(ChatMessage::system(cfg.system_prompt.clone()));
        }
        messages.extend(history);
        messages.push(ChatMessage::user(trimmed));

        on_event(AgentEvent::Thinking {
            model: llm.primary_model.clone(),
        });

        let (used_model, out) = llm
            .complete_stream(&messages, |delta| match delta {
                StreamDelta::Reasoning(r) => on_event(AgentEvent::ReasoningDelta(r)),
                StreamDelta::Content(c) => on_event(AgentEvent::TokenDelta(c)),
            })
            .await?;

        let final_reasoning = out.reasoning.trim().to_string();
        let final_output = out.content.trim().to_string();

        if !final_output.is_empty() {
            self.append_history(session_id, trimmed, &final_output, cfg.history_turns)
                .await;
            self.persist_turn(
                &cfg,
                TurnRecord {
                    timestamp: Utc::now().to_rfc3339(),
                    session_id: session_id.to_string(),
                    source: source.to_string(),
                    model: used_model.clone(),
                    reasoning: final_reasoning.clone(),
                    user: trimmed.to_string(),
                    assistant: final_output.clone(),
                },
            );
        }

        info!(session = %session_id, source = %source, model = %used_model, "Chat turn completed");

        Ok(AgentReply {
            session_id: session_id.to_string(),
            source: source.to_string(),
            model: used_model,
            reasoning: final_reasoning,
            output: final_output,
        })
    }

    async fn load_or_get_history(&self, session_id: &str, cfg: &AppConfig) -> Vec<ChatMessage> {
        let mut guard = self.sessions.lock().await;
        if let Some(existing) = guard.get(session_id) {
            return existing.clone();
        }
        let loaded = self.read_history_from_disk(session_id, cfg);
        guard.insert(session_id.to_string(), loaded.clone());
        loaded
    }

    async fn append_history(
        &self,
        session_id: &str,
        user: &str,
        assistant: &str,
        history_turns: usize,
    ) {
        let mut guard = self.sessions.lock().await;
        let entry = guard.entry(session_id.to_string()).or_default();
        entry.push(ChatMessage::user(user));
        entry.push(ChatMessage::assistant(assistant));
        let max_msgs = history_turns.saturating_mul(2);
        if max_msgs > 0 && entry.len() > max_msgs {
            let drain_count = entry.len() - max_msgs;
            entry.drain(0..drain_count);
        }
    }

    async fn session_path(&self, session_id: &str) -> PathBuf {
        let cfg = self.config.read().await;
        Self::session_path_for(&cfg, session_id)
    }

    fn session_path_for(cfg: &AppConfig, session_id: &str) -> PathBuf {
        let safe: String = session_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        cfg.sessions_dir().join(format!("{safe}.jsonl"))
    }

    fn read_recent_records(session_id: &str, cfg: &AppConfig) -> Vec<TurnRecord> {
        let path = Self::session_path_for(cfg, session_id);
        let Ok(raw) = fs::read_to_string(path) else {
            return Vec::new();
        };
        let mut records: Vec<TurnRecord> = raw
            .lines()
            .filter_map(|line| serde_json::from_str::<TurnRecord>(line).ok())
            .collect();
        if records.len() > cfg.history_turns {
            let keep_from = records.len() - cfg.history_turns;
            records = records.split_off(keep_from);
        }
        records
    }

    fn read_history_from_disk(&self, session_id: &str, cfg: &AppConfig) -> Vec<ChatMessage> {
        let records = Self::read_recent_records(session_id, cfg);
        let mut msgs = Vec::with_capacity(records.len() * 2);
        for rec in records {
            msgs.push(ChatMessage::user(rec.user));
            msgs.push(ChatMessage::assistant(rec.assistant));
        }
        msgs
    }

    fn persist_turn(&self, cfg: &AppConfig, record: TurnRecord) {
        let path = Self::session_path_for(cfg, &record.session_id);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            if let Ok(line) = serde_json::to_string(&record) {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::header, routing::post, Router};
    use tempfile::tempdir;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn streams_sse_reasoning_and_tokens_live() {
        let dir = tempdir().unwrap();
        let app = Router::new().route(
            "/chat/completions",
            post(|| async {
                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"reasoning\":\"checking \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"reasoning\":\"now\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"LightBot!\"}}]}\n\n",
                    "data: [DONE]\n\n"
                );
                ([(header::CONTENT_TYPE, "text/event-stream")], sse)
            }),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let mut cfg = AppConfig::default();
        cfg.home_dir = dir.path().join("home");
        cfg.workspace_dir = dir.path().to_path_buf();
        cfg.openai_base_url = format!("http://{addr}");
        cfg.openai_api_key = "test-key".to_string();
        cfg.openai_model = "mock-sse".to_string();

        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            cfg.openai_api_key.clone(),
            cfg.openai_model.clone(),
            vec![],
            0.0,
        )
        .unwrap();
        let agent = Agent::new(cfg, llm);

        let mut thoughts = Vec::new();
        let mut tokens = Vec::new();
        let reply = agent
            .run_with_events("sse-session", "test", "hi", |ev| match ev {
                AgentEvent::ReasoningDelta(r) => thoughts.push(r),
                AgentEvent::TokenDelta(tok) => tokens.push(tok),
                _ => {}
            })
            .await
            .unwrap();

        assert_eq!(thoughts, vec!["checking ", "now"]);
        assert_eq!(tokens, vec!["Hello ", "LightBot!"]);
        assert_eq!(reply.reasoning, "checking now");
        assert_eq!(reply.output, "Hello LightBot!");
    }
}

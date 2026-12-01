//! Deterministic agent loop with per-session JSONL sliding history.

use crate::config::AppConfig;
use crate::llm::{parse_tool_arguments, ChatMessage, LlmClient, StreamDelta};
use crate::skills::SkillRegistry;
use crate::tools::{auto_recall_lmem, ToolRegistry};
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, info};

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
    pub user: String,
    pub assistant: String,
    pub tools_used: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentReply {
    pub session_id: String,
    pub source: String,
    pub model: String,
    pub output: String,
    pub tools_used: Vec<String>,
    pub turns: usize,
}

/// Live streaming events emitted during `Agent::run_with_events`.
#[derive(Debug, Clone)]
pub enum AgentEvent {
    Thinking {
        turn: usize,
        model: String,
    },
    ReasoningDelta,
    TokenDelta(String),
    ToolStart {
        name: String,
        args_preview: String,
    },
    ToolEnd {
        name: String,
        ok: bool,
        duration_ms: u128,
        summary: String,
    },
}

/// Core agent orchestrating skills, memory, LLM calls, and strict tool execution.
pub struct Agent {
    config: RwLock<AppConfig>,
    llm: RwLock<LlmClient>,
    skills: SkillRegistry,
    tools: Arc<ToolRegistry>,
    sessions: Mutex<HashMap<String, Vec<ChatMessage>>>,
}

impl Agent {
    pub fn new(
        config: AppConfig,
        llm: LlmClient,
        skills: SkillRegistry,
        tools: Arc<ToolRegistry>,
    ) -> Self {
        Self {
            config: RwLock::new(config),
            llm: RwLock::new(llm),
            skills,
            tools,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn tools(&self) -> &Arc<ToolRegistry> {
        &self.tools
    }

    pub fn skills(&self) -> &SkillRegistry {
        &self.skills
    }

    pub async fn config_snapshot(&self) -> AppConfig {
        self.config.read().await.clone()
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

    /// Execute one user prompt inside `session_id` with full tool loop.
    pub async fn run(&self, session_id: &str, source: &str, prompt: &str) -> Result<AgentReply> {
        self.run_with_events(session_id, source, prompt, |_| {}).await
    }

    /// Execute one user prompt while streaming live thinking, tool, and token events.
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
                output: msg,
                tools_used: Vec::new(),
                turns: 0,
            });
        }

        let history = self.load_or_get_history(session_id, &cfg).await;
        let system_prompt = self.compile_system_prompt(trimmed, &cfg);

        let user_content = if cfg.auto_lmem_recall {
            let recalled = auto_recall_lmem(trimmed).await;
            if recalled.is_empty() {
                trimmed.to_string()
            } else {
                format!("{recalled}\n\n{trimmed}")
            }
        } else {
            trimmed.to_string()
        };

        let mut messages = Vec::with_capacity(2 + history.len());
        messages.push(ChatMessage::system(system_prompt));
        messages.extend(history);
        messages.push(ChatMessage::user(&user_content));

        let tool_defs = self.tools.all_definitions();
        let mut tools_used = Vec::new();
        let mut used_model = llm.primary_model.clone();
        let mut final_output = String::new();
        let mut turns = 0usize;

        for turn in 0..cfg.max_turns {
            turns = turn + 1;
            on_event(AgentEvent::Thinking {
                turn: turns,
                model: llm.primary_model.clone(),
            });

            let (model_name, reply_msg) = llm
                .complete_stream(&messages, &tool_defs, |delta| match delta {
                    StreamDelta::Reasoning(_) => on_event(AgentEvent::ReasoningDelta),
                    StreamDelta::Content(c) => on_event(AgentEvent::TokenDelta(c)),
                })
                .await?;
            used_model = model_name;

            let calls = reply_msg.tool_calls.clone().unwrap_or_default();
            if calls.is_empty() {
                final_output = reply_msg.content.unwrap_or_default().trim().to_string();
                break;
            }

            messages.push(reply_msg);
            for call in calls {
                let tool_name = call.function.name;
                let call_id = if call.id.is_empty() {
                    format!("call_{tool_name}")
                } else {
                    call.id
                };
                tools_used.push(tool_name.clone());

                let args_preview = compact_preview(&call.function.arguments, 60);
                on_event(AgentEvent::ToolStart {
                    name: tool_name.clone(),
                    args_preview,
                });
                let started = Instant::now();

                let tool_result = match parse_tool_arguments(&call.function.arguments) {
                    Ok(args) => {
                        debug!(turn = turns, tool = %tool_name, "Executing tool");
                        self.tools.execute(&tool_name, args).await
                    }
                    Err(e) => {
                        format!("ValidationError for '{tool_name}': {e}. Pass a valid JSON object matching the tool schema.")
                    }
                };
                let ok = !tool_result.starts_with("ToolError")
                    && !tool_result.starts_with("ValidationError");
                on_event(AgentEvent::ToolEnd {
                    name: tool_name.clone(),
                    ok,
                    duration_ms: started.elapsed().as_millis(),
                    summary: compact_preview(&tool_result, 80),
                });

                messages.push(ChatMessage::tool_result(call_id, tool_name, tool_result));
            }
        }

        if final_output.is_empty() {
            on_event(AgentEvent::Thinking {
                turn: turns + 1,
                model: llm.primary_model.clone(),
            });
            let (model_name, summary) = llm
                .complete_stream(&messages, &[], |delta| match delta {
                    StreamDelta::Reasoning(_) => on_event(AgentEvent::ReasoningDelta),
                    StreamDelta::Content(c) => on_event(AgentEvent::TokenDelta(c)),
                })
                .await?;
            used_model = model_name;
            final_output = summary.content.unwrap_or_default().trim().to_string();
        }

        if final_output.is_empty() && !tools_used.is_empty() {
            final_output = "Done. Action completed.".to_string();
            on_event(AgentEvent::TokenDelta(final_output.clone()));
        }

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
                    user: trimmed.to_string(),
                    assistant: final_output.clone(),
                    tools_used: tools_used.clone(),
                },
            );
        }

        info!(session = %session_id, source = %source, model = %used_model, turns, tools = ?tools_used, "Turn completed");

        Ok(AgentReply {
            session_id: session_id.to_string(),
            source: source.to_string(),
            model: used_model,
            output: final_output,
            tools_used,
            turns,
        })
    }

    fn compile_system_prompt(&self, prompt: &str, cfg: &AppConfig) -> String {
        let skill_block = self
            .skills
            .compile_for_prompt(prompt, cfg.max_matched_skills);
        if skill_block.is_empty() {
            cfg.system_prompt.clone()
        } else {
            format!("{}\n\n{}", cfg.system_prompt, skill_block)
        }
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

    fn read_history_from_disk(&self, session_id: &str, cfg: &AppConfig) -> Vec<ChatMessage> {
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

fn compact_preview(raw: &str, max_chars: usize) -> String {
    let single_line: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if single_line.chars().count() <= max_chars {
        single_line
    } else {
        let head: String = single_line.chars().take(max_chars).collect();
        format!("{head}…")
    }
}

/// Helper JSON summary for health/tools inspections.
pub fn mcp_status_json(tools: &ToolRegistry) -> serde_json::Value {
    json!({
        "connected_servers": tools.mcp().connected_servers(),
        "failed_servers": tools.mcp().failed_servers(),
        "total_tools": tools.all_definitions().len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, routing::post, Json, Router};
    use serde_json::Value;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::tempdir;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn executes_tool_loop_against_mock_openai_server() {
        let dir = tempdir().unwrap();
        let target_file = dir.path().join("note.txt");
        fs::write(&target_file, "rust agent ready").unwrap();

        let step = Arc::new(AtomicUsize::new(0));
        let app = Router::new()
            .route(
                "/chat/completions",
                post(
                    |State(counter): State<Arc<AtomicUsize>>, Json(_body): Json<Value>| async move {
                        let n = counter.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            Json(json!({
                                "choices": [{
                                    "message": {
                                        "role": "assistant",
                                        "content": null,
                                        "tool_calls": [{
                                            "id": "call_1",
                                            "type": "function",
                                            "function": {
                                                "name": "read_file",
                                                "arguments": "{\"path\":\"note.txt\"}"
                                            }
                                        }]
                                    }
                                }]
                            }))
                        } else {
                            Json(json!({
                                "choices": [{
                                    "message": {
                                        "role": "assistant",
                                        "content": "Verified: note.txt says rust agent ready."
                                    }
                                }]
                            }))
                        }
                    },
                ),
            )
            .with_state(step);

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
        cfg.openai_model = "mock-model".to_string();

        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            cfg.openai_api_key.clone(),
            cfg.openai_model.clone(),
            vec![],
            0.0,
        )
        .unwrap();
        let mcp = Arc::new(crate::mcp::McpManager::default());
        let tools = Arc::new(ToolRegistry::new(cfg.clone(), mcp).unwrap());
        let skills = SkillRegistry::load(&cfg.workspace_dir, &[]);
        let agent = Agent::new(cfg, llm, skills, tools);

        let reply = agent.run("test-session", "test", "Check note.txt").await.unwrap();
        assert_eq!(reply.output, "Verified: note.txt says rust agent ready.");
        assert_eq!(reply.tools_used, vec!["read_file"]);
        assert_eq!(reply.turns, 2);
    }

    #[tokio::test]
    async fn streams_sse_tokens_live_to_event_listener() {
        use axum::http::header;

        let dir = tempdir().unwrap();
        let app = Router::new().route(
            "/chat/completions",
            post(|| async {
                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"reasoning\":\"thinking\"}}]}\n\n",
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
        let mcp = Arc::new(crate::mcp::McpManager::default());
        let tools = Arc::new(ToolRegistry::new(cfg.clone(), mcp).unwrap());
        let skills = SkillRegistry::load(&cfg.workspace_dir, &[]);
        let agent = Agent::new(cfg, llm, skills, tools);

        let mut tokens = Vec::new();
        let mut saw_reasoning = false;
        let reply = agent
            .run_with_events("sse-session", "test", "hi", |ev| match ev {
                AgentEvent::ReasoningDelta => saw_reasoning = true,
                AgentEvent::TokenDelta(tok) => tokens.push(tok),
                _ => {}
            })
            .await
            .unwrap();

        assert!(saw_reasoning);
        assert_eq!(tokens, vec!["Hello ", "LightBot!"]);
        assert_eq!(reply.output, "Hello LightBot!");
    }
}

//! Minimal chat-only agent with live streaming reasoning, answer tokens, and session logs.

use crate::config::{
    merge_sensitive_map, normalize_permission_preset, sanitize_slug, AppConfig, McpServerConfig,
};
use crate::llm::{ChatMessage, LlmClient, ModelsDiscovery, StreamDelta, ToolDefinition};
use crate::tools::mcp::DiscoveredMcpTool;
use crate::tools::{
    make_mcp_wire_name, requires_approval, ToolRegistry, ToolsStateView, TurnDiffTracker,
    TurnFileChanges,
};
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tracing::{info, warn};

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
    pub primary_model_vision: Option<bool>,
    pub vision_model: Option<String>,
    pub vision_base_url: Option<String>,
    pub vision_api_key: Option<String>,
    pub clear_vision_api_key: Option<bool>,
    pub voice_model: Option<String>,
    pub voice_base_url: Option<String>,
    pub voice_api_key: Option<String>,
    pub clear_voice_api_key: Option<bool>,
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
    ToolInputAvailable {
        tool_call_id: String,
        tool_name: String,
        title: String,
        input: Value,
    },
    ToolApprovalRequested {
        approval_id: String,
        tool_call_id: String,
        reason: String,
    },
    ToolOutputAvailable {
        tool_call_id: String,
        output: Value,
    },
    ToolOutputError {
        tool_call_id: String,
        error_text: String,
    },
    ToolOutputDenied {
        tool_call_id: String,
    },
    FileChangesUpdated(TurnFileChanges),
    StepCompleted,
}

/// User decision submitted from the chat UI for a paused mutating tool call.
#[derive(Debug, Clone, Deserialize)]
pub struct PendingToolApproval {
    pub tool_call_id: String,
    pub tool_name: String,
    pub input: Value,
    pub approved: bool,
    pub reason: Option<String>,
}

/// Partial update payload for `PUT /api/tools`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ToolsPatch {
    pub enabled: Option<bool>,
    pub workspace_root: Option<String>,
    pub max_steps: Option<usize>,
    pub confirm_mutations: Option<bool>,
    pub permission_preset: Option<String>,
    pub builtin_enabled: Option<HashMap<String, bool>>,
    pub mcp_servers: Option<Vec<McpServerConfig>>,
}

/// Request payload for `POST /api/tools/mcp/refresh`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RefreshMcpRequest {
    pub id: Option<String>,
    pub server: Option<McpServerConfig>,
}

/// Discovery summary returned by `POST /api/tools/mcp/refresh`.
#[derive(Debug, Clone, Serialize)]
pub struct McpRefreshResult {
    pub server_id: String,
    pub status: String,
    pub error: Option<String>,
    pub tools: Vec<DiscoveredMcpTool>,
}

/// Validated target LLM client and prepared message list for a single chat turn.
pub struct PreparedChat {
    pub chat_id: String,
    pub client: LlmClient,
    pub messages: Vec<ChatMessage>,
    pub pending_approvals: Vec<PendingToolApproval>,
    pub resuming_turn: bool,
    pub cfg: AppConfig,
}

impl PreparedChat {
    pub fn model(&self) -> &str {
        &self.client.primary_model
    }

    pub fn with_permission_preset(mut self, preset: Option<&str>) -> Self {
        if let Some(raw) = preset.map(str::trim).filter(|s| !s.is_empty()) {
            let norm = normalize_permission_preset(raw);
            self.cfg.tools.confirm_mutations = norm != "turbo";
            self.cfg.tools.permission_preset = norm;
        }
        self
    }
}

/// Minimal chat agent orchestrating configuration, session history, tools, and LLM streaming.
pub struct Agent {
    config: RwLock<AppConfig>,
    llm: RwLock<LlmClient>,
    sessions: Mutex<HashMap<String, Vec<ChatMessage>>>,
    tools: Arc<ToolRegistry>,
    turn_diffs: Mutex<HashMap<String, TurnDiffTracker>>,
}

impl Agent {
    pub fn new(config: AppConfig, llm: LlmClient) -> Self {
        Self {
            config: RwLock::new(config),
            llm: RwLock::new(llm),
            sessions: Mutex::new(HashMap::new()),
            tools: Arc::new(ToolRegistry::new()),
            turn_diffs: Mutex::new(HashMap::new()),
        }
    }

    pub async fn config_snapshot(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    pub async fn tools_snapshot(&self) -> ToolsStateView {
        let cfg = self.config.read().await.clone();
        self.tools.snapshot_view(&cfg).await
    }

    pub async fn update_tools_config(&self, patch: ToolsPatch) -> Result<ToolsStateView> {
        let mut cfg = self.config.write().await;
        if let Some(enabled) = patch.enabled {
            cfg.tools.enabled = enabled;
        }
        if let Some(root) = patch.workspace_root {
            cfg.tools.workspace_root = root.trim().to_string();
        }
        if let Some(max_steps) = patch.max_steps {
            cfg.tools.max_steps = max_steps.clamp(1, 20);
        }
        if let Some(preset) = patch.permission_preset {
            let norm = normalize_permission_preset(&preset);
            cfg.tools.permission_preset = norm.clone();
            cfg.tools.confirm_mutations = norm != "turbo";
        } else if let Some(confirm) = patch.confirm_mutations {
            cfg.tools.confirm_mutations = confirm;
            if !confirm {
                cfg.tools.permission_preset = "turbo".to_string();
            } else if cfg.tools.permission_preset == "turbo" {
                cfg.tools.permission_preset = "default".to_string();
            }
        }
        if let Some(builtins) = patch.builtin_enabled {
            for (k, v) in builtins {
                cfg.tools.builtin_enabled.insert(k, v);
            }
        }
        if let Some(servers) = patch.mcp_servers {
            let prev_by_id: HashMap<String, McpServerConfig> = cfg
                .tools
                .mcp_servers
                .iter()
                .map(|s| (s.id.clone(), s.clone()))
                .collect();
            let mut next_servers = Vec::with_capacity(servers.len());
            for mut srv in servers {
                let prev = prev_by_id.get(&srv.id);
                srv.env = merge_sensitive_map(srv.env, prev.map(|p| &p.env));
                srv.headers = merge_sensitive_map(srv.headers, prev.map(|p| &p.headers));
                srv.normalize();
                if let Some(prev_srv) = prev {
                    if srv.tool_enabled.is_empty() && !prev_srv.tool_enabled.is_empty() {
                        srv.tool_enabled = prev_srv.tool_enabled.clone();
                    }
                }
                next_servers.push(srv);
            }
            cfg.tools.mcp_servers = next_servers;
        }
        cfg.save()?;
        let snapshot_cfg = cfg.clone();
        drop(cfg);

        self.tools.prune_stale_servers(&snapshot_cfg.tools).await;
        Ok(self.tools.snapshot_view(&snapshot_cfg).await)
    }

    pub async fn refresh_mcp_server(&self, req: RefreshMcpRequest) -> Result<McpRefreshResult> {
        let cfg = self.config.read().await.clone();
        let workspace_root = cfg.effective_workspace_root();
        let mut target = if let Some(mut srv) = req.server {
            if let Some(prev) = cfg.tools.mcp_servers.iter().find(|s| s.id == srv.id) {
                srv.env = merge_sensitive_map(srv.env, Some(&prev.env));
                srv.headers = merge_sensitive_map(srv.headers, Some(&prev.headers));
            }
            srv.normalize();
            srv
        } else if let Some(id) = req.id {
            cfg.tools
                .mcp_servers
                .iter()
                .find(|s| s.id == id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("MCP server '{id}' not found"))?
        } else {
            anyhow::bail!("Provide 'id' or 'server' payload to refresh MCP tools");
        };
        target.enabled = true;
        let server_id = target.id.clone();
        let (status, error, tools) = self
            .tools
            .refresh_mcp_server(&target, &workspace_root)
            .await;
        Ok(McpRefreshResult {
            server_id,
            status,
            error,
            tools,
        })
    }

    #[allow(dead_code)]
    pub async fn list_models(&self) -> Result<Vec<String>> {
        Ok(self.discover_models_for(None, None).await?.models)
    }

    #[allow(dead_code)]
    pub async fn list_models_for(
        &self,
        base_url: Option<&str>,
        api_key: Option<&str>,
    ) -> Result<Vec<String>> {
        Ok(self.discover_models_for(base_url, api_key).await?.models)
    }

    pub async fn discover_models_for(
        &self,
        base_url: Option<&str>,
        api_key: Option<&str>,
    ) -> Result<ModelsDiscovery> {
        let cfg = self.config.read().await.clone();
        let llm = self.llm.read().await.clone();
        let target_url = base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&llm.base_url);
        let normalized_target = target_url.trim_end_matches('/');
        let target_key = match api_key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(k) => k,
            None if normalized_target == llm.base_url.trim_end_matches('/') => &llm.api_key,
            None if !cfg.vision_base_url.trim().is_empty()
                && normalized_target == cfg.vision_base_url.trim().trim_end_matches('/') =>
            {
                &cfg.vision_api_key
            }
            None if !cfg.voice_base_url.trim().is_empty()
                && normalized_target == cfg.voice_base_url.trim().trim_end_matches('/') =>
            {
                &cfg.voice_api_key
            }
            None => "",
        };
        llm.discover_models_for(target_url, target_key).await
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
        if let Some(primary_vision) = patch.primary_model_vision {
            cfg.primary_model_vision = primary_vision;
        }
        if let Some(vision_model) = patch.vision_model {
            cfg.set_field("vision_model", &vision_model)?;
        }
        if let Some(vision_url) = patch.vision_base_url {
            cfg.set_field("vision_base_url", &vision_url)?;
        }
        if patch.clear_vision_api_key == Some(true) {
            cfg.vision_api_key.clear();
        } else if let Some(vision_key) = patch.vision_api_key {
            if !vision_key.trim().is_empty() {
                cfg.set_field("vision_api_key", &vision_key)?;
            }
        }
        if let Some(voice_model) = patch.voice_model {
            cfg.set_field("voice_model", &voice_model)?;
        }
        if let Some(voice_url) = patch.voice_base_url {
            cfg.set_field("voice_base_url", &voice_url)?;
        }
        if patch.clear_voice_api_key == Some(true) {
            cfg.voice_api_key.clear();
        } else if let Some(voice_key) = patch.voice_api_key {
            if !voice_key.trim().is_empty() {
                cfg.set_field("voice_api_key", &voice_key)?;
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

    /// Prepared chat route and normalized message history for a single turn.
    pub async fn prepare_chat(&self, conversation: Vec<ChatMessage>) -> Result<PreparedChat> {
        self.prepare_chat_turn(conversation, Vec::new()).await
    }

    /// Prepared chat route including pending tool approval decisions from the frontend.
    pub async fn prepare_chat_turn(
        &self,
        conversation: Vec<ChatMessage>,
        pending_approvals: Vec<PendingToolApproval>,
    ) -> Result<PreparedChat> {
        self.prepare_chat_turn_for_chat("web:default".to_string(), conversation, pending_approvals)
            .await
    }

    /// Prepared chat route scoped to `chat_id` so turn diffs survive approval pauses.
    pub async fn prepare_chat_turn_for_chat(
        &self,
        chat_id: String,
        conversation: Vec<ChatMessage>,
        pending_approvals: Vec<PendingToolApproval>,
    ) -> Result<PreparedChat> {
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

        let latest_user_has_images = messages
            .iter()
            .rev()
            .find(|m| m.role == "user")
            .is_some_and(ChatMessage::has_images);

        let target_llm = if latest_user_has_images {
            let vision_model = cfg.vision_model.trim();
            if !vision_model.is_empty() {
                let (v_url, v_key) = cfg.effective_vision_endpoint();
                llm.with_target(v_url, v_key, vision_model, Vec::new())
            } else if cfg.primary_model_vision {
                llm
            } else {
                anyhow::bail!(
                    "Active model '{}' is not marked as vision-capable and no Vision model is configured. Open Settings -> Models to set a Vision model or enable vision for the primary model.",
                    llm.primary_model
                );
            }
        } else {
            if !cfg.primary_model_vision {
                for msg in &mut messages {
                    if msg.has_images() {
                        *msg = msg.without_images();
                    }
                }
            }
            llm
        };

        let resuming_turn = !pending_approvals.is_empty()
            || messages.last().is_some_and(|m| m.role != "user");

        Ok(PreparedChat {
            chat_id,
            client: target_llm,
            messages,
            pending_approvals,
            resuming_turn,
            cfg,
        })
    }

    async fn execute_tool_and_track<F>(
        &self,
        tool_call_id: String,
        tool_name: String,
        input: &Value,
        cfg: &AppConfig,
        tracker: &mut TurnDiffTracker,
        messages: &mut Vec<ChatMessage>,
        on_event: &mut F,
    ) -> bool
    where
        F: FnMut(AgentEvent),
    {
        if matches!(
            tool_name.as_str(),
            "list_mcp_servers" | "add_mcp_server" | "remove_mcp_server"
        ) {
            match self.execute_mcp_builtin_tool(&tool_name, input, cfg).await {
                Ok((output, tools_changed)) => {
                    on_event(AgentEvent::ToolOutputAvailable {
                        tool_call_id: tool_call_id.clone(),
                        output: output.clone(),
                    });
                    messages.push(ChatMessage::tool_result(
                        tool_call_id,
                        tool_name,
                        output.to_string(),
                    ));
                    return tools_changed;
                }
                Err(err) => {
                    on_event(AgentEvent::ToolOutputError {
                        tool_call_id: tool_call_id.clone(),
                        error_text: err.clone(),
                    });
                    messages.push(ChatMessage::tool_result(
                        tool_call_id,
                        tool_name,
                        json!({ "error": err }).to_string(),
                    ));
                    return false;
                }
            }
        }

        match self
            .tools
            .execute_with_outcome(&tool_name, input, cfg)
            .await
        {
            Ok(outcome) => {
                on_event(AgentEvent::ToolOutputAvailable {
                    tool_call_id: tool_call_id.clone(),
                    output: outcome.output.clone(),
                });
                if let Some(file_change) = outcome.file_change {
                    let snapshot = tracker.record(file_change);
                    if !snapshot.files.is_empty() {
                        on_event(AgentEvent::FileChangesUpdated(snapshot));
                    }
                }
                messages.push(ChatMessage::tool_result(
                    tool_call_id,
                    tool_name,
                    outcome.output.to_string(),
                ));
            }
            Err(err) => {
                on_event(AgentEvent::ToolOutputError {
                    tool_call_id: tool_call_id.clone(),
                    error_text: err.clone(),
                });
                messages.push(ChatMessage::tool_result(
                    tool_call_id,
                    tool_name,
                    json!({ "error": err }).to_string(),
                ));
            }
        }
        false
    }

    async fn execute_mcp_builtin_tool(
        &self,
        tool_name: &str,
        input: &Value,
        cfg: &AppConfig,
    ) -> Result<(Value, bool), String> {
        if !cfg.tools.enabled || !ToolRegistry::is_builtin_enabled(&cfg.tools, tool_name) {
            return Err(format!("Tool '{tool_name}' is disabled or not available."));
        }
        match tool_name {
            "list_mcp_servers" => {
                let view = self.tools.snapshot_view(cfg).await;
                Ok((
                    json!({
                        "count": view.mcp_servers.len(),
                        "servers": view.mcp_servers,
                    }),
                    false,
                ))
            }
            "add_mcp_server" => self.exec_add_mcp_server(input).await,
            "remove_mcp_server" => self.exec_remove_mcp_server(input).await,
            other => Err(format!("Unknown MCP tool '{other}'")),
        }
    }

    async fn exec_add_mcp_server(&self, input: &Value) -> Result<(Value, bool), String> {
        let (servers, replace) = parse_mcp_server_entries(input)?;

        let workspace_root = {
            let mut cfg_guard = self.config.write().await;
            let mut next_list = cfg_guard.tools.mcp_servers.clone();

            for mut srv in servers.clone() {
                if let Some(existing_idx) = next_list.iter().position(|s| s.id == srv.id) {
                    if !replace {
                        return Err(format!(
                            "MCP server '{}' already exists (id '{}'). Pass replace: true to update it.",
                            srv.name, srv.id
                        ));
                    }
                    let prev_toggles = next_list[existing_idx].tool_enabled.clone();
                    if srv.tool_enabled.is_empty() && !prev_toggles.is_empty() {
                        srv.tool_enabled = prev_toggles;
                    }
                    next_list[existing_idx] = srv;
                } else {
                    next_list.push(srv);
                }
            }

            cfg_guard.tools.mcp_servers = next_list;
            cfg_guard
                .save()
                .map_err(|e| format!("Failed saving MCP server to config: {e}"))?;
            cfg_guard.effective_workspace_root()
        };

        let mut results = Vec::with_capacity(servers.len());
        for srv in &servers {
            let (status, error, discovered) = self
                .tools
                .refresh_mcp_server(srv, &workspace_root)
                .await;

            let tools_summary: Vec<Value> = discovered
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "wire_name": make_mcp_wire_name(&srv.id, &t.name),
                        "description": t.description,
                        "mutating": t.mutating,
                    })
                })
                .collect();

            results.push(json!({
                "id": srv.id,
                "name": srv.name,
                "transport": srv.transport,
                "status": status,
                "error": error,
                "tools_count": tools_summary.len(),
                "tools": tools_summary,
            }));
        }

        if results.len() == 1 {
            return Ok((results.into_iter().next().unwrap(), true));
        }

        Ok((
            json!({
                "added_count": results.len(),
                "servers": results,
            }),
            true,
        ))
    }

    async fn exec_remove_mcp_server(&self, input: &Value) -> Result<(Value, bool), String> {
        let query = input
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Missing required non-empty string parameter 'id'".to_string())?;
        let slug = sanitize_slug(query);

        let (removed, tools_cfg) = {
            let mut cfg_guard = self.config.write().await;
            let Some(pos) = cfg_guard.tools.mcp_servers.iter().position(|s| {
                s.id == query
                    || (!slug.is_empty() && s.id == slug)
                    || s.name.eq_ignore_ascii_case(query)
            }) else {
                return Err(format!("MCP server '{query}' not found"));
            };
            let removed = cfg_guard.tools.mcp_servers.remove(pos);
            cfg_guard
                .save()
                .map_err(|e| format!("Failed saving config after removing MCP server: {e}"))?;
            (removed, cfg_guard.tools.clone())
        };

        self.tools.prune_stale_servers(&tools_cfg).await;

        Ok((
            json!({
                "removed": true,
                "id": removed.id,
                "name": removed.name,
            }),
            true,
        ))
    }

    /// Stream one chat turn from a pre-validated [`PreparedChat`], executing enabled tools in a loop.
    pub async fn stream_prepared_with_events<F>(
        &self,
        prepared: PreparedChat,
        mut on_event: F,
    ) -> Result<AgentReply>
    where
        F: FnMut(AgentEvent),
    {
        let PreparedChat {
            chat_id,
            client,
            mut messages,
            pending_approvals,
            resuming_turn,
            mut cfg,
        } = prepared;

        let mut tracker = if !resuming_turn {
            self.turn_diffs.lock().await.remove(&chat_id);
            TurnDiffTracker::default()
        } else {
            self.turn_diffs
                .lock()
                .await
                .remove(&chat_id)
                .unwrap_or_default()
        };

        on_event(AgentEvent::Thinking {
            model: client.primary_model.clone(),
        });

        let effective_preset = cfg.tools.effective_permission_preset();
        self.tools.ensure_mcp_ready(&cfg).await;
        let mut active_tools = self.tools.active_tools(&cfg.tools).await;
        let mut wire_tools: Vec<ToolDefinition> = ToolRegistry::to_wire_definitions(&active_tools);

        if !pending_approvals.is_empty() {
            let mut tools_changed = false;
            for item in pending_approvals {
                if item.approved {
                    if self
                        .execute_tool_and_track(
                            item.tool_call_id,
                            item.tool_name,
                            &item.input,
                            &cfg,
                            &mut tracker,
                            &mut messages,
                            &mut on_event,
                        )
                        .await
                    {
                        tools_changed = true;
                    }
                } else {
                    on_event(AgentEvent::ToolOutputDenied {
                        tool_call_id: item.tool_call_id.clone(),
                    });
                    let reason = item
                        .reason
                        .filter(|r| !r.trim().is_empty())
                        .unwrap_or_else(|| "Tool execution denied by user.".to_string());
                    messages.push(ChatMessage::tool_result(
                        item.tool_call_id,
                        item.tool_name,
                        json!({ "denied": reason }).to_string(),
                    ));
                }
            }
            if tools_changed {
                cfg = self.config.read().await.clone();
                cfg.tools.permission_preset = effective_preset.clone();
                active_tools = self.tools.active_tools(&cfg.tools).await;
                wire_tools = ToolRegistry::to_wire_definitions(&active_tools);
            }
            on_event(AgentEvent::StepCompleted);
        }

        let max_steps = cfg.tools.max_steps.clamp(1, 20);
        let mut used_model = client.primary_model.clone();
        let mut all_reasoning = String::new();
        let mut final_output = String::new();

        for step in 0..max_steps {
            let tools_for_step: &[ToolDefinition] = if step + 1 == max_steps && step > 0 {
                &[]
            } else {
                &wire_tools
            };

            let res = client
                .complete_stream_with_tools(&messages, tools_for_step, |delta| match delta {
                    StreamDelta::Reasoning(r) => on_event(AgentEvent::ReasoningDelta(r)),
                    StreamDelta::Content(c) => on_event(AgentEvent::TokenDelta(c)),
                })
                .await;

            let (model_name, out) = match res {
                Ok(pair) => pair,
                Err(err) if !wire_tools.is_empty() && looks_like_unsupported_tools_err(&err) => {
                    warn!(error = %err, "Provider rejected tools schema; retrying without tools");
                    wire_tools.clear();
                    client
                        .complete_stream_with_tools(&messages, &[], |delta| match delta {
                            StreamDelta::Reasoning(r) => on_event(AgentEvent::ReasoningDelta(r)),
                            StreamDelta::Content(c) => on_event(AgentEvent::TokenDelta(c)),
                        })
                        .await?
                }
                Err(err) => return Err(err),
            };

            used_model = model_name;
            if !out.reasoning.is_empty() {
                if !all_reasoning.is_empty() {
                    all_reasoning.push('\n');
                }
                all_reasoning.push_str(out.reasoning.trim());
            }

            if out.tool_calls.is_empty() {
                final_output = out.content.trim().to_string();
                break;
            }

            messages.push(ChatMessage::assistant_tool_calls(
                out.content.clone(),
                out.tool_calls.clone(),
            ));

            let mut approval_needed = Vec::new();
            let mut parsed_calls = Vec::with_capacity(out.tool_calls.len());

            for call in out.tool_calls {
                let parsed_input = serde_json::from_str::<Value>(&call.arguments)
                    .unwrap_or_else(|_| json!({ "raw": call.arguments }));
                let meta = active_tools.iter().find(|t| t.wire_name == call.name);
                let title = meta
                    .map(|m| m.display_name.clone())
                    .unwrap_or_else(|| call.name.clone());
                let mutating = meta.is_some_and(|m| m.mutating);

                on_event(AgentEvent::ToolInputAvailable {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    title,
                    input: parsed_input.clone(),
                });

                parsed_calls.push((call, parsed_input, mutating));
            }

            let mut tools_changed = false;
            let mut pending_question = false;
            for (call, parsed_input, mutating) in parsed_calls {
                if call.name == "ask_question" {
                    pending_question = true;
                    continue;
                }
                if requires_approval(&effective_preset, &call.name, mutating) {
                    let approval_id = format!("appr_{}", call.id);
                    approval_needed.push((approval_id, call.id, call.name));
                } else if self
                    .execute_tool_and_track(
                        call.id,
                        call.name,
                        &parsed_input,
                        &cfg,
                        &mut tracker,
                        &mut messages,
                        &mut on_event,
                    )
                    .await
                {
                    tools_changed = true;
                }
            }

            if tools_changed {
                cfg = self.config.read().await.clone();
                cfg.tools.permission_preset = effective_preset.clone();
                active_tools = self.tools.active_tools(&cfg.tools).await;
                wire_tools = ToolRegistry::to_wire_definitions(&active_tools);
            }

            if !approval_needed.is_empty() || pending_question {
                self.turn_diffs.lock().await.insert(chat_id, tracker);
                for (approval_id, tool_call_id, tool_name) in approval_needed {
                    on_event(AgentEvent::ToolApprovalRequested {
                        approval_id,
                        tool_call_id,
                        reason: format!("Approve running '{tool_name}'?"),
                    });
                }
                return Ok(AgentReply {
                    session_id: "web".to_string(),
                    source: "web".to_string(),
                    model: used_model,
                    reasoning: all_reasoning,
                    output: String::new(),
                });
            }

            on_event(AgentEvent::StepCompleted);
        }

        Ok(AgentReply {
            session_id: "web".to_string(),
            source: "web".to_string(),
            model: used_model,
            reasoning: all_reasoning,
            output: final_output,
        })
    }

    /// Stream one chat turn from an explicit conversation history (used by Vercel AI SDK endpoint).
    #[allow(dead_code)]
    pub async fn stream_messages_with_events<F>(
        &self,
        conversation: Vec<ChatMessage>,
        on_event: F,
    ) -> Result<AgentReply>
    where
        F: FnMut(AgentEvent),
    {
        let prepared = self.prepare_chat(conversation).await?;
        self.stream_prepared_with_events(prepared, on_event).await
    }

    /// Transcribe recorded/uploaded audio using the configured voice (STT) model.
    pub async fn transcribe_audio(
        &self,
        audio_bytes: Vec<u8>,
        filename: &str,
        mime_type: &str,
    ) -> Result<String> {
        let cfg = self.config.read().await.clone();
        let voice_model = cfg.voice_model.trim();
        if voice_model.is_empty() {
            anyhow::bail!(
                "Voice model is not configured. Open Settings -> Models to set a Voice (STT) model."
            );
        }
        let (base_url, api_key) = cfg.effective_voice_endpoint();
        let llm = self.llm.read().await.clone();
        llm.transcribe_audio(base_url, api_key, voice_model, audio_bytes, filename, mime_type)
            .await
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

fn looks_like_unsupported_tools_err(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}").to_lowercase();
    (msg.contains("http 400") || msg.contains("http 422"))
        && (msg.contains("does not support tools")
            || msg.contains("tools is not supported")
            || msg.contains("tool calling is not supported")
            || msg.contains("unknown field `tools`")
            || msg.contains("unrecognized request argument"))
}

fn parse_mcp_server_entries(input: &Value) -> Result<(Vec<McpServerConfig>, bool), String> {
    let replace = input
        .get("replace")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if let Some(raw_json) = input
        .get("config_json")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let parsed: Value = serde_json::from_str(raw_json)
            .map_err(|e| format!("Invalid JSON in 'config_json': {e}"))?;
        let (servers, inner_replace) = parse_mcp_server_entries(&parsed)?;
        return Ok((servers, replace || inner_replace));
    }

    if let Some(servers_obj) = input
        .get("mcpServers")
        .or_else(|| input.get("mcp_servers"))
        .and_then(Value::as_object)
    {
        let mut out = Vec::with_capacity(servers_obj.len());
        for (key, spec) in servers_obj {
            out.push(build_mcp_server_config(key, spec)?);
        }
        if out.is_empty() {
            return Err("'mcpServers' object cannot be empty".to_string());
        }
        return Ok((out, replace));
    }

    if let Some(name) = input
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok((vec![build_mcp_server_config(name, input)?], replace));
    }

    if let Some(obj) = input.as_object() {
        let nested_entries: Vec<(&String, &Value)> = obj
            .iter()
            .filter(|(k, v)| k.as_str() != "replace" && v.is_object())
            .collect();
        if !nested_entries.is_empty() && nested_entries.len() == obj.iter().filter(|(k, _)| k.as_str() != "replace").count() {
            let mut out = Vec::with_capacity(nested_entries.len());
            for (key, spec) in nested_entries {
                out.push(build_mcp_server_config(key, spec)?);
            }
            return Ok((out, replace));
        }
    }

    Err("Provide either 'name' + 'command'/'url' or an 'mcpServers' JSON block".to_string())
}

fn build_mcp_server_config(default_name: &str, spec: &Value) -> Result<McpServerConfig, String> {
    let name = spec
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_name.trim())
        .to_string();
    if name.is_empty() {
        return Err("MCP server name cannot be empty".to_string());
    }

    let transport = spec
        .get("transport")
        .or_else(|| spec.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("stdio")
        .to_string();
    let command = spec
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let args = parse_string_list(spec.get("args"))?;
    let env = parse_string_map(spec.get("env"))?;
    let url = spec
        .get("url")
        .or_else(|| spec.get("serverUrl"))
        .or_else(|| spec.get("httpUrl"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let headers = parse_string_map(spec.get("headers"))?;

    let mut srv = McpServerConfig {
        id: String::new(),
        name,
        transport,
        enabled: spec.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        command,
        args,
        env,
        url,
        headers,
        tool_enabled: HashMap::new(),
    };
    srv.normalize();

    if srv.transport == "http" {
        if srv.url.is_empty()
            || (!srv.url.starts_with("http://") && !srv.url.starts_with("https://"))
        {
            return Err(format!(
                "HTTP MCP server '{}' requires a valid 'url' starting with http:// or https://",
                srv.name
            ));
        }
    } else if srv.command.is_empty() {
        return Err(format!(
            "Stdio MCP server '{}' requires 'command' (or provide 'url' for http transport)",
            srv.name
        ));
    }

    Ok(srv)
}

fn parse_string_list(val: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(v) = val else {
        return Ok(Vec::new());
    };
    if v.is_null() {
        return Ok(Vec::new());
    }
    if let Some(raw_str) = v.as_str() {
        return Ok(raw_str
            .split_whitespace()
            .map(ToOwned::to_owned)
            .collect());
    }
    let arr = v
        .as_array()
        .ok_or_else(|| "Expected array of strings for 'args'".to_string())?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .map(str::trim)
            .ok_or_else(|| "Each entry in 'args' must be a string".to_string())?;
        if !s.is_empty() {
            out.push(s.to_string());
        }
    }
    Ok(out)
}

fn parse_string_map(val: Option<&Value>) -> Result<HashMap<String, String>, String> {
    let Some(v) = val else {
        return Ok(HashMap::new());
    };
    if v.is_null() {
        return Ok(HashMap::new());
    }
    let obj = v
        .as_object()
        .ok_or_else(|| "Expected key-value string object".to_string())?;
    let mut out = HashMap::with_capacity(obj.len());
    for (k, raw_val) in obj {
        let clean_key = k.trim();
        if clean_key.is_empty() {
            return Err("Map key cannot be empty".to_string());
        }
        let s = match raw_val {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => return Err(format!("Value for '{clean_key}' must be a string")),
        };
        out.insert(clean_key.to_string(), s);
    }
    Ok(out)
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

        let cfg = AppConfig {
            home_dir: dir.path().join("home"),
            workspace_dir: dir.path().to_path_buf(),
            openai_base_url: format!("http://{addr}"),
            openai_api_key: "test-key".to_string(),
            openai_model: "mock-sse".to_string(),
            ..Default::default()
        };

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

    #[tokio::test]
    async fn blocks_images_when_vision_unconfigured_and_routes_when_set() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc as StdArc;

        let primary_hits = StdArc::new(AtomicUsize::new(0));
        let vision_hits = StdArc::new(AtomicUsize::new(0));

        let primary_hits_ref = StdArc::clone(&primary_hits);
        let primary_app = Router::new().route(
            "/chat/completions",
            post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let hits = StdArc::clone(&primary_hits_ref);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    // Follow-up text turn to text-only primary model must have old images stripped
                    let serialized = body.to_string();
                    assert!(!serialized.contains("image_url"));
                    ([(header::CONTENT_TYPE, "text/event-stream")], "data: {\"choices\":[{\"delta\":{\"content\":\"from-primary\"}}]}\n\ndata: [DONE]\n\n")
                }
            }),
        );
        let primary_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let primary_addr = primary_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(primary_listener, primary_app).await.unwrap();
        });

        let vision_hits_ref = StdArc::clone(&vision_hits);
        let vision_app = Router::new().route(
            "/chat/completions",
            post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let hits = StdArc::clone(&vision_hits_ref);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    assert!(body.to_string().contains("image_url"));
                    ([(header::CONTENT_TYPE, "text/event-stream")], "data: {\"choices\":[{\"delta\":{\"content\":\"from-vision\"}}]}\n\ndata: [DONE]\n\n")
                }
            }),
        );
        let vision_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let vision_addr = vision_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(vision_listener, vision_app).await.unwrap();
        });

        let dir = tempdir().unwrap();
        let home_dir = dir.path().join("home");
        let cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: dir.path().to_path_buf(),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: format!("http://{primary_addr}"),
            openai_model: "text-only".to_string(),
            ..Default::default()
        };

        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            "k".to_string(),
            cfg.openai_model.clone(),
            vec![],
            0.0,
        )
        .unwrap();
        let agent = Agent::new(cfg, llm);

        let img_convo = vec![ChatMessage::user_with_images(
            "what is this?",
            vec!["data:image/png;base64,AAAA".to_string()],
        )];

        // 1. Blocked before hitting primary model
        let blocked = agent.prepare_chat(img_convo.clone()).await;
        assert!(blocked.is_err());
        assert_eq!(primary_hits.load(Ordering::SeqCst), 0);

        // 2. Configure dedicated vision_model on separate endpoint -> routes to vision endpoint
        agent
            .apply_settings_patch(SettingsPatch {
                vision_model: Some("vision-vl".to_string()),
                vision_base_url: Some(format!("http://{vision_addr}")),
                ..Default::default()
            })
            .await
            .unwrap();
        let reply = agent
            .stream_messages_with_events(img_convo.clone(), |_| {})
            .await
            .unwrap();
        assert_eq!(reply.model, "vision-vl");
        assert_eq!(reply.output, "from-vision");
        assert_eq!(vision_hits.load(Ordering::SeqCst), 1);
        assert_eq!(primary_hits.load(Ordering::SeqCst), 0);

        // 3. Follow-up text-only turn routes to text-only primary model with old images stripped
        let mut followup = img_convo;
        followup.push(ChatMessage::assistant("It is a diagram."));
        followup.push(ChatMessage::user("Summarize that in 3 words."));
        let reply2 = agent
            .stream_messages_with_events(followup, |_| {})
            .await
            .unwrap();
        assert_eq!(reply2.model, "text-only");
        assert_eq!(reply2.output, "from-primary");
        assert_eq!(primary_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn adds_lists_calls_and_removes_mcp_server_via_tools() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc as StdArc;

        // 1. Mock HTTP MCP server exposing `ping_echo`
        let mcp_app = Router::new().route(
            "/mcp",
            post(|axum::Json(req): axum::Json<Value>| async move {
                let id = req.get("id").cloned().unwrap_or(Value::Null);
                let method = req.get("method").and_then(Value::as_str).unwrap_or("");
                let resp = match method {
                    "initialize" => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": "2024-11-05",
                            "capabilities": { "tools": {} },
                            "serverInfo": { "name": "demo-mcp", "version": "1.0" }
                        }
                    }),
                    "notifications/initialized" => json!({}),
                    "tools/list" => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "tools": [{
                                "name": "ping_echo",
                                "description": "Echo back a test message",
                                "inputSchema": {
                                    "type": "object",
                                    "properties": { "text": { "type": "string" } },
                                    "required": ["text"]
                                }
                            }]
                        }
                    }),
                    "tools/call" => {
                        let text = req["params"]["arguments"]["text"]
                            .as_str()
                            .unwrap_or("");
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": format!("mcp-echo:{text}") }]
                            }
                        })
                    }
                    _ => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": "Unknown method" }
                    }),
                };
                axum::Json(resp)
            }),
        );
        let mcp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mcp_addr = mcp_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(mcp_listener, mcp_app).await.unwrap();
        });

        // 2. Mock OpenAI LLM exercising add_mcp_server -> newly discovered MCP tool -> list -> remove
        let step_counter = StdArc::new(AtomicUsize::new(0));
        let step_ref = StdArc::clone(&step_counter);
        let mcp_url = format!("http://{mcp_addr}/mcp");
        let llm_app = Router::new().route(
            "/chat/completions",
            post(move |axum::Json(body): axum::Json<Value>| {
                let step = step_ref.fetch_add(1, Ordering::SeqCst);
                let url = mcp_url.clone();
                async move {
                    let tools_str = body["tools"].to_string();
                    let sse = match step {
                        0 => {
                            assert!(tools_str.contains("add_mcp_server"));
                            assert!(!tools_str.contains("mcp__demo_mcp__ping_echo"));
                            let args = json!({
                                "name": "Demo MCP",
                                "transport": "http",
                                "url": url,
                            })
                            .to_string();
                            format!(
                                "data: {}\n\ndata: [DONE]\n\n",
                                json!({
                                    "choices": [{
                                        "delta": {
                                            "tool_calls": [{
                                                "index": 0,
                                                "id": "call_add",
                                                "function": {
                                                    "name": "add_mcp_server",
                                                    "arguments": args
                                                }
                                            }]
                                        }
                                    }]
                                })
                            )
                        }
                        1 => {
                            // Newly connected MCP tool is immediately exposed in next step!
                            assert!(tools_str.contains("mcp__demo_mcp__ping_echo"));
                            format!(
                                "data: {}\n\ndata: [DONE]\n\n",
                                json!({
                                    "choices": [{
                                        "delta": {
                                            "tool_calls": [{
                                                "index": 0,
                                                "id": "call_mcp",
                                                "function": {
                                                    "name": "mcp__demo_mcp__ping_echo",
                                                    "arguments": "{\"text\":\"hello\"}"
                                                }
                                            }]
                                        }
                                    }]
                                })
                            )
                        }
                        2 => {
                            assert!(body["messages"].to_string().contains("mcp-echo:hello"));
                            format!(
                                "data: {}\n\ndata: [DONE]\n\n",
                                json!({
                                    "choices": [{
                                        "delta": {
                                            "tool_calls": [
                                                {
                                                    "index": 0,
                                                    "id": "call_list",
                                                    "function": {
                                                        "name": "list_mcp_servers",
                                                        "arguments": "{}"
                                                    }
                                                },
                                                {
                                                    "index": 1,
                                                    "id": "call_rm",
                                                    "function": {
                                                        "name": "remove_mcp_server",
                                                        "arguments": "{\"id\":\"demo_mcp\"}"
                                                    }
                                                }
                                            ]
                                        }
                                    }]
                                })
                            )
                        }
                        _ => {
                            // Removed MCP tool is no longer advertised to the model
                            assert!(!tools_str.contains("mcp__demo_mcp__ping_echo"));
                            "data: {\"choices\":[{\"delta\":{\"content\":\"MCP flow verified.\"}}]}\n\ndata: [DONE]\n\n".to_string()
                        }
                    };
                    ([(header::CONTENT_TYPE, "text/event-stream")], sse)
                }
            }),
        );
        let llm_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(llm_listener, llm_app).await.unwrap();
        });

        let dir = tempdir().unwrap();
        let home_dir = dir.path().join("home");
        let mut cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: dir.path().join("work"),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: format!("http://{llm_addr}"),
            openai_api_key: "k".to_string(),
            openai_model: "mock-mcp".to_string(),
            ..Default::default()
        };
        cfg.tools.confirm_mutations = false;
        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            "k".to_string(),
            "mock-mcp".to_string(),
            vec![],
            0.0,
        )
        .unwrap();
        let agent = Agent::new(cfg, llm);

        let reply = agent
            .stream_messages_with_events(
                vec![ChatMessage::user("Add Demo MCP, call ping_echo, list and remove it")],
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(reply.output, "MCP flow verified.");
        let snapshot = agent.tools_snapshot().await;
        assert!(snapshot.mcp_servers.is_empty());
    }

    #[test]
    fn parses_mcp_servers_json_and_config_json_formats() {
        let user_json = json!({
            "mcpServers": {
                "native-assistant-mcp": {
                    "command": "uvx",
                    "args": [
                        "--from",
                        "git+https://github.com/krishnakanthpathi/native-assistant-mcp",
                        "native-assistant-mcp"
                    ]
                }
            }
        });
        let (servers, replace) = parse_mcp_server_entries(&user_json).unwrap();
        assert!(!replace);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].id, "native_assistant_mcp");
        assert_eq!(servers[0].name, "native-assistant-mcp");
        assert_eq!(servers[0].transport, "stdio");
        assert_eq!(servers[0].command, "uvx");
        assert_eq!(
            servers[0].args,
            vec![
                "--from",
                "git+https://github.com/krishnakanthpathi/native-assistant-mcp",
                "native-assistant-mcp",
            ]
        );

        let wrapped = json!({
            "config_json": user_json.to_string(),
            "replace": true
        });
        let (servers2, replace2) = parse_mcp_server_entries(&wrapped).unwrap();
        assert!(replace2);
        assert_eq!(servers2.len(), 1);
        assert_eq!(servers2[0].id, "native_assistant_mcp");
    }

    #[test]
    fn enforces_four_permission_presets_accurately() {
        // request_review: every tool except ask_question asks approval
        assert!(requires_approval("request_review", "read_file", false));
        assert!(requires_approval("request_review", "write_file", true));
        assert!(!requires_approval("request_review", "ask_question", false));

        // default: mutating tools ask approval; reads do not
        assert!(!requires_approval("default", "read_file", false));
        assert!(requires_approval("default", "edit_file", true));
        assert!(requires_approval("default", "run_command", true));

        // auto: file edits run automatically; shell & MCP config changes ask approval
        assert!(!requires_approval("auto", "read_file", false));
        assert!(!requires_approval("auto", "write_file", true));
        assert!(!requires_approval("auto", "edit_file", true));
        assert!(requires_approval("auto", "run_command", true));
        assert!(requires_approval("auto", "add_mcp_server", true));

        // turbo: no approval prompts
        assert!(!requires_approval("turbo", "read_file", false));
        assert!(!requires_approval("turbo", "edit_file", true));
        assert!(!requires_approval("turbo", "run_command", true));
    }
}

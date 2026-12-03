//! Unified registry and execution layer for built-in tools and MCP servers.

pub mod builtin;
pub mod diff;
pub mod mcp;

use crate::config::{
    mask_sensitive_map, normalize_permission_preset, sanitize_slug, AppConfig, McpServerConfig,
    ToolsConfig,
};
use crate::llm::ToolDefinition;
use builtin::{builtin_specs, execute_builtin_with_diff, find_builtin_spec, ToolExecOutcome};
pub use diff::{TurnDiffTracker, TurnFileChanges};
use mcp::{DiscoveredMcpTool, McpConnection};
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::Duration;
use tokio::sync::Mutex;

/// Wire + UI specification for a currently enabled tool.
#[derive(Debug, Clone)]
pub struct ActiveTool {
    pub wire_name: String,
    pub display_name: String,
    pub description: String,
    pub parameters: Value,
    pub mutating: bool,
    pub target: ToolTarget,
}

#[derive(Debug, Clone)]
pub enum ToolTarget {
    Builtin(String),
    Mcp {
        server_id: String,
        tool_name: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct BuiltinToolView {
    pub name: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub mutating: bool,
    pub default_enabled: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpToolView {
    pub name: String,
    pub wire_name: String,
    pub description: String,
    pub mutating: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpServerView {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub enabled: bool,
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    pub url: String,
    pub headers: HashMap<String, String>,
    pub tool_enabled: HashMap<String, bool>,
    pub status: String,
    pub error: Option<String>,
    pub tools: Vec<McpToolView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolsConfigView {
    pub enabled: bool,
    pub workspace_root: String,
    pub effective_workspace_root: String,
    pub max_steps: usize,
    pub confirm_mutations: bool,
    pub permission_preset: String,
}

/// Decide whether a tool call needs in-chat approval under `permission_preset`.
pub fn requires_approval(permission_preset: &str, tool_name: &str, mutating: bool) -> bool {
    if tool_name == "ask_question" {
        return false;
    }
    match normalize_permission_preset(permission_preset).as_str() {
        "request_review" => true,
        "auto" => mutating && !matches!(tool_name, "write_file" | "edit_file"),
        "turbo" => false,
        _ => mutating,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolsStateView {
    pub config: ToolsConfigView,
    pub builtins: Vec<BuiltinToolView>,
    pub mcp_servers: Vec<McpServerView>,
}

#[derive(Default)]
struct CachedMcpEntry {
    signature: u64,
    connection: Option<McpConnection>,
    tools: Vec<DiscoveredMcpTool>,
    status: String,
    error: Option<String>,
}

/// Manages built-in tool metadata/execution alongside live MCP connections and per-tool toggles.
pub struct ToolRegistry {
    http: Client,
    mcp_cache: Mutex<HashMap<String, CachedMcpEntry>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            mcp_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_builtin_enabled(cfg: &ToolsConfig, name: &str) -> bool {
        if !cfg.enabled {
            return false;
        }
        let default_on = find_builtin_spec(name)
            .map(|s| s.default_enabled)
            .unwrap_or(false);
        cfg.builtin_enabled.get(name).copied().unwrap_or(default_on)
    }

    /// Ensure enabled MCP servers have populated `tools` lists in cache, ignoring transient server failures
    /// so other working tools still run.
    pub async fn ensure_mcp_ready(&self, cfg: &AppConfig) {
        if !cfg.tools.enabled {
            return;
        }
        let workspace_root = cfg.effective_workspace_root();
        for srv in &cfg.tools.mcp_servers {
            if !srv.enabled {
                continue;
            }
            let sig = server_signature(srv);
            let needs_connect = {
                let cache = self.mcp_cache.lock().await;
                match cache.get(&srv.id) {
                    Some(entry) if entry.signature == sig && entry.connection.is_some() => false,
                    _ => true,
                }
            };
            if needs_connect {
                let _ = self.refresh_mcp_server(srv, &workspace_root).await;
            }
        }
    }

    /// Connect (or reconnect) an MCP server and cache its discovered tools list.
    pub async fn refresh_mcp_server(
        &self,
        srv: &McpServerConfig,
        workspace_root: &Path,
    ) -> (String, Option<String>, Vec<DiscoveredMcpTool>) {
        let mut normalized = srv.clone();
        normalized.normalize();
        let sig = server_signature(&normalized);

        match McpConnection::connect(&normalized, workspace_root).await {
            Ok(conn) => match conn.list_tools().await {
                Ok(tools) => {
                    let mut cache = self.mcp_cache.lock().await;
                    cache.insert(
                        normalized.id.clone(),
                        CachedMcpEntry {
                            signature: sig,
                            connection: Some(conn),
                            tools: tools.clone(),
                            status: "connected".to_string(),
                            error: None,
                        },
                    );
                    ("connected".to_string(), None, tools)
                }
                Err(err) => {
                    let mut cache = self.mcp_cache.lock().await;
                    cache.insert(
                        normalized.id.clone(),
                        CachedMcpEntry {
                            signature: sig,
                            connection: Some(conn),
                            tools: Vec::new(),
                            status: "error".to_string(),
                            error: Some(err.clone()),
                        },
                    );
                    ("error".to_string(), Some(err), Vec::new())
                }
            },
            Err(err) => {
                let mut cache = self.mcp_cache.lock().await;
                cache.insert(
                    normalized.id.clone(),
                    CachedMcpEntry {
                        signature: sig,
                        connection: None,
                        tools: Vec::new(),
                        status: "error".to_string(),
                        error: Some(err.clone()),
                    },
                );
                ("error".to_string(), Some(err), Vec::new())
            }
        }
    }

    /// Remove cached entries for MCP servers deleted from config.
    pub async fn prune_stale_servers(&self, cfg: &ToolsConfig) {
        let valid_ids: std::collections::HashSet<&str> =
            cfg.mcp_servers.iter().map(|s| s.id.as_str()).collect();
        let mut cache = self.mcp_cache.lock().await;
        cache.retain(|k, entry| {
            let keep = valid_ids.contains(k.as_str());
            if !keep {
                return false;
            }
            if let Some(srv) = cfg.mcp_servers.iter().find(|s| s.id == *k) {
                if !srv.enabled || server_signature(srv) != entry.signature {
                    entry.connection = None;
                }
            }
            true
        });
    }

    /// Build the list of active tools enabled by `cfg`, ready for LLM schemas and dispatch.
    pub async fn active_tools(&self, cfg: &ToolsConfig) -> Vec<ActiveTool> {
        if !cfg.enabled {
            return Vec::new();
        }
        let mut out = Vec::new();
        for spec in builtin_specs() {
            if Self::is_builtin_enabled(cfg, spec.name) {
                out.push(ActiveTool {
                    wire_name: spec.name.to_string(),
                    display_name: spec.title.to_string(),
                    description: spec.description.to_string(),
                    parameters: spec.parameters,
                    mutating: spec.mutating,
                    target: ToolTarget::Builtin(spec.name.to_string()),
                });
            }
        }

        let cache = self.mcp_cache.lock().await;
        for srv in &cfg.mcp_servers {
            if !srv.enabled {
                continue;
            }
            let Some(entry) = cache.get(&srv.id) else {
                continue;
            };
            for tool in &entry.tools {
                if !srv.is_tool_enabled(&tool.name) {
                    continue;
                }
                let wire_name = make_mcp_wire_name(&srv.id, &tool.name);
                out.push(ActiveTool {
                    wire_name,
                    display_name: format!("{} / {}", display_server_name(srv), tool.name),
                    description: if tool.description.trim().is_empty() {
                        format!("MCP tool '{}' from {}", tool.name, display_server_name(srv))
                    } else {
                        tool.description.clone()
                    },
                    parameters: tool.input_schema.clone(),
                    mutating: tool.mutating,
                    target: ToolTarget::Mcp {
                        server_id: srv.id.clone(),
                        tool_name: tool.name.clone(),
                    },
                });
            }
        }

        out
    }

    pub fn to_wire_definitions(tools: &[ActiveTool]) -> Vec<ToolDefinition> {
        tools
            .iter()
            .map(|t| ToolDefinition {
                name: t.wire_name.clone(),
                description: t.description.clone(),
                parameters: t.parameters.clone(),
            })
            .collect()
    }

    /// Execute one enabled tool call by `wire_name`.
    #[allow(dead_code)]
    pub async fn execute(
        &self,
        wire_name: &str,
        arguments: &Value,
        cfg: &AppConfig,
    ) -> Result<Value, String> {
        self.execute_with_outcome(wire_name, arguments, cfg)
            .await
            .map(|res| res.output)
    }

    /// Execute one enabled tool call by `wire_name`, returning output JSON and any file diff snapshot.
    pub async fn execute_with_outcome(
        &self,
        wire_name: &str,
        arguments: &Value,
        cfg: &AppConfig,
    ) -> Result<ToolExecOutcome, String> {
        if !cfg.tools.enabled {
            return Err("Tools are disabled in settings.".to_string());
        }
        let workspace_root = cfg.effective_workspace_root();
        let active = self.active_tools(&cfg.tools).await;
        let Some(tool) = active.into_iter().find(|t| t.wire_name == wire_name) else {
            return Err(format!("Tool '{wire_name}' is disabled or not available."));
        };

        match tool.target {
            ToolTarget::Builtin(name) => {
                execute_builtin_with_diff(&name, arguments, &workspace_root, &self.http).await
            }
            ToolTarget::Mcp {
                server_id,
                tool_name,
            } => {
                let wrap = |res: Result<Value, String>| {
                    res.map(|output| ToolExecOutcome {
                        output,
                        file_change: None,
                    })
                };
                let conn = {
                    let cache = self.mcp_cache.lock().await;
                    cache
                        .get(&server_id)
                        .and_then(|e| e.connection.as_ref())
                        .map(|c| match c {
                            McpConnection::Stdio(s) => McpConnection::Stdio(s.clone()),
                            McpConnection::Http(h) => McpConnection::Http(h.clone()),
                        })
                };
                if let Some(conn) = conn {
                    return wrap(conn.call_tool(&tool_name, arguments).await);
                }
                let srv = cfg
                    .tools
                    .mcp_servers
                    .iter()
                    .find(|s| s.id == server_id && s.enabled)
                    .ok_or_else(|| format!("MCP server '{server_id}' is disabled or removed"))?;
                let (status, err, _) = self.refresh_mcp_server(srv, &workspace_root).await;
                if status != "connected" {
                    return Err(err.unwrap_or_else(|| format!("MCP server '{server_id}' failed")));
                }
                let cache = self.mcp_cache.lock().await;
                let conn = cache
                    .get(&server_id)
                    .and_then(|e| e.connection.as_ref())
                    .ok_or_else(|| format!("MCP server '{server_id}' connection unavailable"))?;
                wrap(conn.call_tool(&tool_name, arguments).await)
            }
        }
    }

    /// Build safe JSON state view for `GET /api/tools`.
    pub async fn snapshot_view(&self, cfg: &AppConfig) -> ToolsStateView {
        let builtins = builtin_specs()
            .into_iter()
            .map(|s| BuiltinToolView {
                name: s.name,
                category: s.category,
                title: s.title,
                description: s.description,
                mutating: s.mutating,
                default_enabled: s.default_enabled,
                enabled: cfg
                    .tools
                    .builtin_enabled
                    .get(s.name)
                    .copied()
                    .unwrap_or(s.default_enabled),
            })
            .collect();

        let cache = self.mcp_cache.lock().await;
        let mcp_servers = cfg
            .tools
            .mcp_servers
            .iter()
            .map(|srv| {
                let cached = cache.get(&srv.id);
                let tools = cached
                    .map(|e| {
                        e.tools
                            .iter()
                            .map(|t| McpToolView {
                                name: t.name.clone(),
                                wire_name: make_mcp_wire_name(&srv.id, &t.name),
                                description: t.description.clone(),
                                mutating: t.mutating,
                                enabled: srv.is_tool_enabled(&t.name),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let status = if !srv.enabled {
                    "disabled".to_string()
                } else {
                    cached
                        .map(|e| e.status.clone())
                        .unwrap_or_else(|| "idle".to_string())
                };
                McpServerView {
                    id: srv.id.clone(),
                    name: srv.name.clone(),
                    transport: srv.transport.clone(),
                    enabled: srv.enabled,
                    command: srv.command.clone(),
                    args: srv.args.clone(),
                    env: mask_sensitive_map(&srv.env),
                    url: srv.url.clone(),
                    headers: mask_sensitive_map(&srv.headers),
                    tool_enabled: srv.tool_enabled.clone(),
                    status,
                    error: cached.and_then(|e| e.error.clone()),
                    tools,
                }
            })
            .collect();

        ToolsStateView {
            config: ToolsConfigView {
                enabled: cfg.tools.enabled,
                workspace_root: cfg.tools.workspace_root.clone(),
                effective_workspace_root: cfg.effective_workspace_root().display().to_string(),
                max_steps: cfg.tools.max_steps,
                confirm_mutations: cfg.tools.confirm_mutations,
                permission_preset: cfg.tools.effective_permission_preset(),
            },
            builtins,
            mcp_servers,
        }
    }
}

fn display_server_name(srv: &McpServerConfig) -> &str {
    if srv.name.trim().is_empty() {
        &srv.id
    } else {
        srv.name.trim()
    }
}

fn server_signature(srv: &McpServerConfig) -> u64 {
    let mut hasher = DefaultHasher::new();
    srv.id.hash(&mut hasher);
    srv.transport.hash(&mut hasher);
    srv.command.hash(&mut hasher);
    srv.args.hash(&mut hasher);
    srv.url.hash(&mut hasher);
    let mut env_sorted: Vec<_> = srv.env.iter().collect();
    env_sorted.sort_by_key(|(k, _)| *k);
    env_sorted.hash(&mut hasher);
    let mut hdr_sorted: Vec<_> = srv.headers.iter().collect();
    hdr_sorted.sort_by_key(|(k, _)| *k);
    hdr_sorted.hash(&mut hasher);
    hasher.finish()
}

/// Build an OpenAI-safe function name (`^[a-zA-Z0-9_-]{1,64}$`) for an MCP tool.
pub fn make_mcp_wire_name(server_id: &str, tool_name: &str) -> String {
    let srv_part = sanitize_slug(server_id);
    let tool_part = sanitize_slug(tool_name);
    let full = format!("mcp__{srv_part}__{tool_part}");
    if full.len() <= 64 {
        return full;
    }
    let mut hasher = DefaultHasher::new();
    full.hash(&mut hasher);
    let digest = format!("{:06x}", hasher.finish() & 0xFFFFFF);
    let prefix: String = full.chars().take(57).collect();
    format!("{prefix}_{digest}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use serde_json::json;
    use tempfile::tempdir;
    use tokio::net::TcpListener;

    #[test]
    fn mcp_wire_name_stays_within_64_chars() {
        let short = make_mcp_wire_name("github", "create_issue");
        assert_eq!(short, "mcp__github__create_issue");

        let long = make_mcp_wire_name(
            "very_long_organization_mcp_server_name",
            "extremely_long_mcp_tool_operation_identifier_that_exceeds_limit",
        );
        assert!(long.len() <= 64);
        assert!(long.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }

    #[tokio::test]
    async fn connects_http_mcp_lists_tools_toggles_and_executes() {
        let app = Router::new().route(
            "/mcp",
            post(|Json(req): Json<Value>| async move {
                let id = req.get("id").cloned();
                let method = req.get("method").and_then(Value::as_str).unwrap_or("");
                match method {
                    "initialize" => Json(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": "2024-11-05",
                            "capabilities": {},
                            "serverInfo": { "name": "mock-mcp", "version": "1.0.0" }
                        }
                    })),
                    "tools/list" => Json(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "tools": [
                                {
                                    "name": "ping",
                                    "description": "Returns pong",
                                    "inputSchema": {
                                        "type": "object",
                                        "properties": { "msg": { "type": "string" } }
                                    }
                                },
                                {
                                    "name": "secret_op",
                                    "description": "Disabled op",
                                    "inputSchema": { "type": "object", "properties": {} }
                                }
                            ]
                        }
                    })),
                    "tools/call" => {
                        let msg = req["params"]["arguments"]["msg"]
                            .as_str()
                            .unwrap_or("empty");
                        Json(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": format!("pong:{msg}") }]
                            }
                        }))
                    }
                    _ => Json(json!({})),
                }
            }),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = tempdir().unwrap();
        let mut cfg = AppConfig {
            workspace_dir: dir.path().to_path_buf(),
            ..Default::default()
        };
        let mut srv = McpServerConfig {
            id: "demo".to_string(),
            name: "Demo HTTP".to_string(),
            transport: "http".to_string(),
            enabled: true,
            url: format!("http://{addr}/mcp"),
            ..Default::default()
        };
        srv.tool_enabled.insert("secret_op".to_string(), false);
        cfg.tools.builtin_enabled.insert("run_command".to_string(), false);
        cfg.tools.mcp_servers.push(srv);

        let reg = ToolRegistry::new();
        reg.ensure_mcp_ready(&cfg).await;
        let active = reg.active_tools(&cfg.tools).await;

        assert!(active.iter().any(|t| t.wire_name == "mcp__demo__ping"));
        assert!(!active.iter().any(|t| t.wire_name == "mcp__demo__secret_op"));
        assert!(!active.iter().any(|t| t.wire_name == "run_command"));

        let res = reg
            .execute("mcp__demo__ping", &json!({ "msg": "hello" }), &cfg)
            .await
            .unwrap();
        assert_eq!(res["text"], "pong:hello");

        let blocked = reg
            .execute("run_command", &json!({ "command": "echo hi" }), &cfg)
            .await
            .unwrap_err();
        assert!(blocked.contains("disabled"));
    }
}

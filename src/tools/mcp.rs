//! Model Context Protocol (MCP) JSON-RPC 2.0 client supporting `stdio` subprocesses and `http` endpoints.

use crate::config::McpServerConfig;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{oneshot, Mutex};
use tokio::time::timeout;

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const MCP_TIMEOUT: Duration = Duration::from_secs(30);
const MCP_STDIO_INIT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_STDERR_LINES: usize = 25;

/// Single tool returned by an MCP server's `tools/list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredMcpTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, alias = "inputSchema")]
    pub input_schema: Value,
    #[serde(default)]
    pub mutating: bool,
}

/// Live persistent handle for an MCP server (`stdio` child process or `http` session).
pub enum McpConnection {
    Stdio(Arc<StdioMcpClient>),
    Http(Arc<HttpMcpClient>),
}

impl McpConnection {
    pub async fn connect(cfg: &McpServerConfig, workspace_root: &Path) -> Result<Self, String> {
        if cfg.transport == "http" {
            let client = HttpMcpClient::connect(cfg).await?;
            Ok(Self::Http(Arc::new(client)))
        } else {
            let client = StdioMcpClient::connect(cfg, workspace_root).await?;
            Ok(Self::Stdio(Arc::new(client)))
        }
    }

    pub async fn list_tools(&self) -> Result<Vec<DiscoveredMcpTool>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;

        for _ in 0..16 {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let result = self.request("tools/list", params).await?;
            let list = result
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| "MCP tools/list response missing 'tools' array".to_string())?;
            for item in list {
                let Some(name) = item.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let description = item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let mut schema = item
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                if !schema.is_object() {
                    schema = json!({ "type": "object", "properties": {} });
                }
                let destructive = item
                    .get("annotations")
                    .and_then(|a| a.get("destructiveHint"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.push(DiscoveredMcpTool {
                    name: name.to_string(),
                    description,
                    input_schema: schema,
                    mutating: destructive,
                });
            }
            cursor = result
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            if cursor.is_none() {
                break;
            }
        }

        Ok(out)
    }

    pub async fn call_tool(&self, tool_name: &str, arguments: &Value) -> Result<Value, String> {
        let args_obj = if arguments.is_object() {
            arguments.clone()
        } else {
            json!({})
        };
        let result = self
            .request(
                "tools/call",
                json!({
                    "name": tool_name,
                    "arguments": args_obj,
                }),
            )
            .await?;

        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let text = extract_mcp_result_text(&result);
        if is_error {
            return Err(if text.is_empty() {
                format!("MCP tool '{tool_name}' returned an error")
            } else {
                text
            });
        }
        Ok(if let Some(sc) = result.get("structuredContent") {
            json!({ "text": text, "structured": sc })
        } else {
            json!({ "text": text, "raw": result })
        })
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        match self {
            Self::Stdio(c) => c.request(method, params).await,
            Self::Http(c) => c.request(method, params).await,
        }
    }
}

fn extract_mcp_result_text(result: &Value) -> String {
    let Some(items) = result.get("content").and_then(Value::as_array) else {
        return result.to_string();
    };
    let mut parts = Vec::new();
    for item in items {
        if let Some(txt) = item.get("text").and_then(Value::as_str) {
            parts.push(txt.to_string());
        } else if let Some(uri) = item.get("uri").and_then(Value::as_str) {
            parts.push(format!("[resource: {uri}]"));
        } else {
            parts.push(item.to_string());
        }
    }
    parts.join("\n")
}

/// Persistent `stdio` MCP client keeping one spawned child alive across turns.
pub struct StdioMcpClient {
    stdin: Mutex<ChildStdin>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    next_id: AtomicU64,
    _child: Mutex<Child>,
}

impl StdioMcpClient {
    async fn connect(cfg: &McpServerConfig, workspace_root: &Path) -> Result<Self, String> {
        let cmd_str = cfg.command.trim();
        if cmd_str.is_empty() {
            return Err(format!("MCP server '{}' command cannot be empty", cfg.name));
        }

        let mut cmd = Command::new(cmd_str);
        cmd.args(&cfg.args)
            .envs(&cfg.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if !cfg.env.contains_key("PATH") {
            if let Some(augmented) = augmented_path_env() {
                cmd.env("PATH", augmented);
            }
        }
        if workspace_root.is_dir() {
            cmd.current_dir(workspace_root);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed starting MCP server '{}' ({cmd_str}): {e}", cfg.name))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "MCP child process stdin unavailable".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "MCP child process stdout unavailable".to_string())?;
        let stderr = child.stderr.take();

        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let stderr_tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));

        if let Some(stderr_pipe) = stderr {
            let tail_ref = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut err_lines = BufReader::new(stderr_pipe).lines();
                while let Ok(Some(line)) = err_lines.next_line().await {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let mut buf = tail_ref.lock().await;
                    if buf.len() >= MAX_STDERR_LINES {
                        buf.pop_front();
                    }
                    buf.push_back(trimmed.to_string());
                }
            });
        }

        let pending_reader = Arc::clone(&pending);
        let stderr_for_close = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() || !trimmed.starts_with('{') {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                let Some(id_val) = msg.get("id").and_then(Value::as_u64) else {
                    continue;
                };
                if let Some(tx) = pending_reader.lock().await.remove(&id_val) {
                    if let Some(err) = msg.get("error") {
                        let err_msg = err
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("MCP JSON-RPC error");
                        let _ = tx.send(Err(err_msg.to_string()));
                    } else {
                        let _ = tx.send(Ok(msg.get("result").cloned().unwrap_or(Value::Null)));
                    }
                }
            }
            // Give stderr reader a brief moment to drain final exit lines before formatting error.
            tokio::time::sleep(Duration::from_millis(30)).await;
            let tail = format_stderr_tail(&stderr_for_close).await;
            let close_msg = if tail.is_empty() {
                "MCP server process closed stdout".to_string()
            } else {
                format!("MCP server process closed stdout ({tail})")
            };
            let mut map = pending_reader.lock().await;
            for (_, tx) in map.drain() {
                let _ = tx.send(Err(close_msg.clone()));
            }
        });

        let client = Self {
            stdin: Mutex::new(stdin),
            pending,
            stderr_tail,
            next_id: AtomicU64::new(1),
            _child: Mutex::new(child),
        };

        client.initialize().await?;
        Ok(client)
    }

    async fn initialize(&self) -> Result<(), String> {
        let _ = self
            .request_with_timeout(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "lightbot", "version": env!("CARGO_PKG_VERSION") }
                }),
                MCP_STDIO_INIT_TIMEOUT,
            )
            .await?;

        self.notify("notifications/initialized", json!({})).await
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }))
        .map_err(|e| format!("Failed serializing MCP notification: {e}"))?;
        let mut stdin = self.stdin.lock().await;
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .map_err(|e| format!("Failed writing MCP notification: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("Failed flushing MCP stdin: {e}"))?;
        Ok(())
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        self.request_with_timeout(method, params, MCP_TIMEOUT).await
    }

    async fn request_with_timeout(
        &self,
        method: &str,
        params: Value,
        wait: Duration,
    ) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);

        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|e| format!("Failed serializing MCP request: {e}"))?;

        {
            let mut stdin = self.stdin.lock().await;
            if let Err(e) = stdin.write_all(format!("{line}\n").as_bytes()).await {
                self.pending.lock().await.remove(&id);
                return Err(format!("Failed writing MCP stdin: {e}"));
            }
            if let Err(e) = stdin.flush().await {
                self.pending.lock().await.remove(&id);
                return Err(format!("Failed flushing MCP stdin: {e}"));
            }
        }

        match timeout(wait, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err("MCP request canceled".to_string()),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                let tail = format_stderr_tail(&self.stderr_tail).await;
                if tail.is_empty() {
                    Err(format!("MCP '{method}' timed out after {}s", wait.as_secs()))
                } else {
                    Err(format!(
                        "MCP '{method}' timed out after {}s ({tail})",
                        wait.as_secs()
                    ))
                }
            }
        }
    }
}

async fn format_stderr_tail(buf: &Arc<Mutex<VecDeque<String>>>) -> String {
    let lines: Vec<String> = buf.lock().await.iter().cloned().collect();
    if lines.is_empty() {
        return String::new();
    }
    let joined = lines.join(" | ");
    let char_count = joined.chars().count();
    if char_count > 360 {
        let suffix: String = joined.chars().skip(char_count - 359).collect();
        format!("…{suffix}")
    } else {
        joined
    }
}

fn augmented_path_env() -> Option<std::ffi::OsString> {
    let mut dirs_list: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let mut extras = vec![
        std::path::PathBuf::from("/opt/homebrew/bin"),
        std::path::PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = dirs::home_dir() {
        extras.push(home.join(".local/bin"));
        extras.push(home.join(".cargo/bin"));
    }
    for dir in extras {
        if dir.is_dir() && !dirs_list.contains(&dir) {
            dirs_list.push(dir);
        }
    }
    std::env::join_paths(dirs_list).ok()
}

/// Remote HTTP / Streamable-HTTP MCP client supporting JSON and SSE responses.
pub struct HttpMcpClient {
    http: Client,
    url: String,
    headers: HashMap<String, String>,
    session_id: Mutex<Option<String>>,
    next_id: AtomicU64,
}

impl HttpMcpClient {
    async fn connect(cfg: &McpServerConfig) -> Result<Self, String> {
        let url = cfg.url.trim().to_string();
        let parsed =
            reqwest::Url::parse(&url).map_err(|e| format!("Invalid MCP URL '{url}': {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(format!("Unsupported MCP URL scheme '{}'", parsed.scheme()));
        }
        let http = Client::builder()
            .timeout(MCP_TIMEOUT)
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| format!("Failed building MCP HTTP client: {e}"))?;

        let client = Self {
            http,
            url,
            headers: cfg.headers.clone(),
            session_id: Mutex::new(None),
            next_id: AtomicU64::new(1),
        };
        client.initialize().await?;
        Ok(client)
    }

    async fn initialize(&self) -> Result<(), String> {
        let _ = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "lightbot", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;

        // Send best-effort initialized notification; some lightweight HTTP MCP servers omit notifications.
        let _ = self
            .send_payload(json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized",
                "params": {}
            }))
            .await;
        Ok(())
    }

    async fn send_payload(&self, payload: Value) -> Result<Option<Value>, String> {
        let mut req = self
            .http
            .post(&self.url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            );
        for (k, v) in &self.headers {
            if !k.trim().is_empty() {
                req = req.header(k.trim(), v.as_str());
            }
        }
        if let Some(sid) = self.session_id.lock().await.as_deref() {
            req = req.header("Mcp-Session-Id", sid);
        }

        let resp = req
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Failed connecting to MCP endpoint '{}': {e}", self.url))?;
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
        {
            *self.session_id.lock().await = Some(sid.to_string());
        }

        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        let body = resp
            .text()
            .await
            .map_err(|e| format!("Failed reading MCP HTTP body: {e}"))?;

        if !status.is_success() {
            let preview: String = body.chars().take(240).collect();
            return Err(format!("MCP HTTP {status}: {preview}"));
        }
        if body.trim().is_empty() {
            return Ok(None);
        }

        if content_type.contains("text/event-stream") || body.trim_start().starts_with("data:") {
            let mut last_json: Option<Value> = None;
            for line in body.lines() {
                let trimmed = line.trim();
                if let Some(data) = trimmed.strip_prefix("data:") {
                    let candidate = data.trim();
                    if candidate.is_empty() || candidate == "[DONE]" {
                        continue;
                    }
                    if let Ok(parsed) = serde_json::from_str::<Value>(candidate) {
                        last_json = Some(parsed);
                    }
                }
            }
            return Ok(last_json);
        }

        let parsed: Value =
            serde_json::from_str(&body).map_err(|e| format!("Invalid MCP JSON response: {e}"))?;
        Ok(Some(parsed))
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = self
            .send_payload(json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            }))
            .await?
            .ok_or_else(|| format!("Empty HTTP response for MCP '{method}'"))?;

        if let Some(err) = msg.get("error") {
            let err_msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("MCP JSON-RPC error");
            return Err(err_msg.to_string());
        }
        Ok(msg.get("result").cloned().unwrap_or(Value::Null))
    }
}

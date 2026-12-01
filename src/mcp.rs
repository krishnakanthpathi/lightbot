//! Lightweight stdio JSON-RPC 2.0 MCP client.
//!
//! Connects to MCP servers defined in `mcp_config.json` (e.g., `whatsapp-mcp`,
//! `discord-bot-mcp`, `native-assistant-mcp`), discovers their tools via
//! `tools/list`, and routes `tools/call` requests with per-call timeouts.

use crate::config::McpServerConfig;
use crate::llm::{ToolDefinition, ToolFunctionDef};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use tokio::time::timeout;
use tracing::{debug, info, warn};

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Metadata for a single discovered MCP tool.
#[derive(Debug, Clone)]
pub struct McpToolSpec {
    pub exposed_name: String,
    pub server_name: String,
    pub remote_name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcRequest<'a> {
    jsonrpc: &'static str,
    id: u64,
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<Value>,
}

#[derive(Debug, Serialize)]
struct JsonRpcNotification<'a> {
    jsonrpc: &'static str,
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct JsonRpcResponse {
    id: Option<Value>,
    result: Option<Value>,
    error: Option<JsonRpcError>,
}

#[derive(Debug, Deserialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

struct McpConnection {
    _child: Child,
    io: Mutex<McpIo>,
    next_id: AtomicU64,
}

struct McpIo {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl McpConnection {
    async fn spawn(name: &str, cfg: &McpServerConfig) -> Result<Self> {
        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        for (k, v) in &cfg.env {
            cmd.env(k, expand_env_vars(v));
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed spawning MCP server '{name}' ({})", cfg.command))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("Missing stdin for MCP server '{name}'"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("Missing stdout for MCP server '{name}'"))?;

        let conn = Self {
            _child: child,
            io: Mutex::new(McpIo {
                stdin,
                stdout: BufReader::new(stdout),
            }),
            next_id: AtomicU64::new(1),
        };

        conn.initialize().await?;
        Ok(conn)
    }

    async fn initialize(&self) -> Result<()> {
        let params = json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": "lightbot",
                "version": env!("CARGO_PKG_VERSION")
            }
        });
        let _ = self
            .request("initialize", Some(params), Duration::from_secs(20))
            .await?;
        self.notify("notifications/initialized", None).await?;
        Ok(())
    }

    async fn notify(&self, method: &str, params: Option<Value>) -> Result<()> {
        let note = JsonRpcNotification {
            jsonrpc: "2.0",
            method,
            params,
        };
        let mut payload = serde_json::to_string(&note)?;
        payload.push('\n');
        let mut io = self.io.lock().await;
        io.stdin.write_all(payload.as_bytes()).await?;
        io.stdin.flush().await?;
        Ok(())
    }

    async fn request(&self, method: &str, params: Option<Value>, wait: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req = JsonRpcRequest {
            jsonrpc: "2.0",
            id,
            method,
            params,
        };
        let mut payload = serde_json::to_string(&req)?;
        payload.push('\n');

        let mut io = self.io.lock().await;
        io.stdin.write_all(payload.as_bytes()).await?;
        io.stdin.flush().await?;

        let read_fut = async {
            let mut line = String::new();
            loop {
                line.clear();
                let n = io.stdout.read_line(&mut line).await?;
                if n == 0 {
                    return Err(anyhow!("MCP server closed stdout unexpectedly"));
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(resp) = serde_json::from_str::<JsonRpcResponse>(trimmed) else {
                    debug!(raw = trimmed, "Ignoring non-JSON-RPC line from MCP stdout");
                    continue;
                };
                if resp.id.as_ref().and_then(|v| v.as_u64()) == Some(id) {
                    if let Some(err) = resp.error {
                        return Err(anyhow!("MCP error {}: {}", err.code, err.message));
                    }
                    return Ok(resp.result.unwrap_or(Value::Null));
                }
            }
        };

        timeout(wait, read_fut)
            .await
            .map_err(|_| anyhow!("MCP request '{method}' timed out after {}s", wait.as_secs()))?
    }

    async fn list_tools(&self) -> Result<Vec<(String, String, Value)>> {
        let res = self
            .request("tools/list", Some(json!({})), Duration::from_secs(20))
            .await?;
        let tools_arr = res
            .get("tools")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut out = Vec::with_capacity(tools_arr.len());
        for t in tools_arr {
            let Some(name) = t.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let desc = t
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let schema = t
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
            out.push((name.to_string(), desc, schema));
        }
        Ok(out)
    }

    async fn call_tool(&self, name: &str, arguments: Value) -> Result<String> {
        let res = self
            .request(
                "tools/call",
                Some(json!({
                    "name": name,
                    "arguments": arguments
                })),
                Duration::from_secs(45),
            )
            .await?;

        let is_error = res
            .get("isError")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let text = format_mcp_content(&res);
        if is_error {
            Err(anyhow!("MCP tool '{name}' failed: {text}"))
        } else {
            Ok(text)
        }
    }
}

/// Manages active stdio MCP server processes and routes tool invocations.
#[derive(Default)]
pub struct McpManager {
    servers: HashMap<String, Arc<McpConnection>>,
    tools: HashMap<String, McpToolSpec>,
    failed_servers: HashMap<String, String>,
}

impl McpManager {
    /// Connect to all configured MCP servers, continuing past individual failures.
    pub async fn connect_all(configs: &HashMap<String, McpServerConfig>) -> Self {
        let mut mgr = Self::default();
        let mut names: Vec<&String> = configs.keys().collect();
        names.sort();

        for name in names {
            let cfg = &configs[name];
            match McpConnection::spawn(name, cfg).await {
                Ok(conn) => {
                    let conn = Arc::new(conn);
                    match conn.list_tools().await {
                        Ok(discovered) => {
                            info!(server = %name, count = discovered.len(), "Connected MCP server");
                            for (remote_name, description, input_schema) in discovered {
                                let exposed_name = if mgr.tools.contains_key(&remote_name) {
                                    format!("{}__{}", sanitize_ident(name), remote_name)
                                } else {
                                    remote_name.clone()
                                };
                                mgr.tools.insert(
                                    exposed_name.clone(),
                                    McpToolSpec {
                                        exposed_name,
                                        server_name: name.clone(),
                                        remote_name,
                                        description,
                                        input_schema,
                                    },
                                );
                            }
                            mgr.servers.insert(name.clone(), conn);
                        }
                        Err(e) => {
                            warn!(server = %name, error = %e, "Failed listing MCP tools");
                            mgr.failed_servers.insert(name.clone(), e.to_string());
                        }
                    }
                }
                Err(e) => {
                    warn!(server = %name, error = %e, "Failed starting MCP server");
                    mgr.failed_servers.insert(name.clone(), e.to_string());
                }
            }
        }
        mgr
    }

    pub fn connected_servers(&self) -> Vec<String> {
        let mut s: Vec<String> = self.servers.keys().cloned().collect();
        s.sort();
        s
    }

    pub fn failed_servers(&self) -> &HashMap<String, String> {
        &self.failed_servers
    }

    pub fn has_server(&self, name: &str) -> bool {
        self.servers.contains_key(name)
    }

    pub fn tool_specs(&self) -> Vec<&McpToolSpec> {
        let mut out: Vec<&McpToolSpec> = self.tools.values().collect();
        out.sort_by(|a, b| a.exposed_name.cmp(&b.exposed_name));
        out
    }

    pub fn get_tool(&self, exposed_name: &str) -> Option<&McpToolSpec> {
        self.tools.get(exposed_name)
    }

    pub fn to_llm_definitions(&self) -> Vec<ToolDefinition> {
        self.tool_specs()
            .into_iter()
            .map(|t| ToolDefinition {
                kind: "function".to_string(),
                function: ToolFunctionDef {
                    name: t.exposed_name.clone(),
                    description: t.description.clone(),
                    parameters: t.input_schema.clone(),
                },
            })
            .collect()
    }

    pub async fn call_exposed_tool(&self, exposed_name: &str, args: Value) -> Result<String> {
        let spec = self
            .tools
            .get(exposed_name)
            .ok_or_else(|| anyhow!("Unknown MCP tool '{exposed_name}'"))?;
        self.call_server_tool(&spec.server_name, &spec.remote_name, args)
            .await
    }

    pub async fn call_server_tool(
        &self,
        server_name: &str,
        remote_tool: &str,
        args: Value,
    ) -> Result<String> {
        let conn = self
            .servers
            .get(server_name)
            .ok_or_else(|| anyhow!("MCP server '{server_name}' is not connected"))?;
        conn.call_tool(remote_tool, args).await
    }
}

fn format_mcp_content(res: &Value) -> String {
    if let Some(arr) = res.get("content").and_then(|v| v.as_array()) {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(txt) = item.get("text").and_then(|v| v.as_str()) {
                parts.push(txt.to_string());
            } else {
                parts.push(item.to_string());
            }
        }
        let joined = parts.join("\n").trim().to_string();
        if !joined.is_empty() {
            return joined;
        }
    }
    if let Some(sc) = res.get("structuredContent") {
        return sc.to_string();
    }
    res.to_string()
}

fn sanitize_ident(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn expand_env_vars(input: &str) -> String {
    let mut out = input.to_string();
    for (k, v) in std::env::vars() {
        let brace = format!("${{{k}}}");
        let plain = format!("${k}");
        if out.contains(&brace) {
            out = out.replace(&brace, &v);
        }
        if out.contains(&plain) {
            out = out.replace(&plain, &v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[tokio::test]
    async fn connects_to_mock_stdio_mcp_server_and_calls_tool() {
        let mut script = NamedTempFile::new().unwrap();
        writeln!(
            script,
            r#"import sys, json
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    req = json.loads(line)
    if 'id' not in req: continue
    m = req['method']
    if m == 'initialize':
        res = {{"protocolVersion": "2024-11-05", "capabilities": {{}}, "serverInfo": {{"name": "mock", "version": "1.0"}}}}
    elif m == 'tools/list':
        res = {{"tools": [{{"name": "echo_ping", "description": "Echo message", "inputSchema": {{"type": "object", "properties": {{"text": {{"type": "string"}}}}, "required": ["text"]}}}}]}}
    elif m == 'tools/call':
        args = req['params']['arguments']
        res = {{"content": [{{"type": "text", "text": "pong: " + args['text']}}]}}
    else:
        res = {{}}
    print(json.dumps({{"jsonrpc": "2.0", "id": req['id'], "result": res}}), flush=True)
"#
        )
        .unwrap();

        let mut servers = HashMap::new();
        servers.insert(
            "mock-mcp".to_string(),
            McpServerConfig {
                command: "python3".to_string(),
                args: vec![script.path().display().to_string()],
                env: HashMap::new(),
            },
        );

        let mgr = McpManager::connect_all(&servers).await;
        assert!(mgr.has_server("mock-mcp"));
        assert!(mgr.get_tool("echo_ping").is_some());

        let out = mgr
            .call_exposed_tool("echo_ping", json!({"text": "hello"}))
            .await
            .unwrap();
        assert_eq!(out, "pong: hello");
    }
}

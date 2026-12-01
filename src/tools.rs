//! Native built-in tools, LightMem (`lmem`) bridge, and strict schema validation.

use crate::config::AppConfig;
use crate::llm::{ToolDefinition, ToolFunctionDef};
use crate::mcp::McpManager;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

const MAX_OUTPUT_CHARS: usize = 12_000;

/// Unified tool registry covering native tools and connected MCP tools.
pub struct ToolRegistry {
    config: AppConfig,
    http: Client,
    mcp: Arc<McpManager>,
}

impl ToolRegistry {
    pub fn new(config: AppConfig, mcp: Arc<McpManager>) -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("lightbot/0.1")
            .build()
            .context("Failed building web_fetch client")?;
        Ok(Self { config, http, mcp })
    }

    pub fn mcp(&self) -> &Arc<McpManager> {
        &self.mcp
    }

    /// Return all native + MCP tool definitions for OpenAI `tools` payload.
    pub fn all_definitions(&self) -> Vec<ToolDefinition> {
        let mut defs = native_tool_definitions();
        let existing: HashSet<String> = defs.iter().map(|d| d.function.name.clone()).collect();
        for mcp_def in self.mcp.to_llm_definitions() {
            if !existing.contains(&mcp_def.function.name) {
                defs.push(mcp_def);
            }
        }
        defs
    }

    /// Validate arguments against schema and run the requested tool.
    pub async fn execute(&self, name: &str, args: Value) -> String {
        if let Some(schema) = self.schema_for(name) {
            if let Err(err) = validate_against_schema(&schema, &args) {
                return format!("ValidationError for '{name}': {err}");
            }
        }

        let res = match name {
            "read_file" => self.tool_read_file(&args).await,
            "write_file" => self.tool_write_file(&args).await,
            "edit_file" => self.tool_edit_file(&args).await,
            "list_dir" => self.tool_list_dir(&args).await,
            "run_shell" => self.tool_run_shell(&args).await,
            "web_fetch" => self.tool_web_fetch(&args).await,
            "lmem_recall" => self.tool_lmem(&args, "recall").await,
            "lmem_answer" => self.tool_lmem(&args, "answer").await,
            "lmem_remember" => self.tool_lmem(&args, "remember").await,
            other => self.mcp.call_exposed_tool(other, args).await,
        };

        match res {
            Ok(out) => truncate_chars(&out, MAX_OUTPUT_CHARS),
            Err(err) => format!("ToolError for '{name}': {err}"),
        }
    }

    fn schema_for(&self, name: &str) -> Option<Value> {
        native_tool_definitions()
            .into_iter()
            .find(|d| d.function.name == name)
            .map(|d| d.function.parameters)
            .or_else(|| self.mcp.get_tool(name).map(|m| m.input_schema.clone()))
    }

    fn resolve_path(&self, raw: &str) -> Result<PathBuf> {
        let expanded = if let Some(rest) = raw.strip_prefix("~/") {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(rest)
        } else {
            PathBuf::from(raw)
        };

        let candidate = if expanded.is_absolute() {
            expanded
        } else {
            self.config.workspace_dir.join(expanded)
        };

        if self.config.restrict_workspace {
            let ws = fs::canonicalize(&self.config.workspace_dir)
                .unwrap_or_else(|_| self.config.workspace_dir.clone());
            let norm = normalize_lexical(&candidate);
            if !norm.starts_with(&ws) {
                return Err(anyhow!(
                    "Path '{}' is outside restricted workspace '{}'",
                    norm.display(),
                    ws.display()
                ));
            }
        }
        Ok(candidate)
    }

    async fn tool_read_file(&self, args: &Value) -> Result<String> {
        let path_str = req_str(args, "path")?;
        let path = self.resolve_path(path_str)?;
        let content = tokio::fs::read_to_string(&path)
            .await
            .with_context(|| format!("Cannot read {}", path.display()))?;

        let start = args
            .get("start_line")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;
        let end = args
            .get("end_line")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);

        let lines: Vec<&str> = content.lines().collect();
        if lines.is_empty() {
            return Ok("(empty file)".to_string());
        }
        let s_idx = (start - 1).min(lines.len().saturating_sub(1));
        let e_idx = end.unwrap_or(lines.len()).min(lines.len());
        if s_idx >= e_idx {
            return Ok("(empty line range)".to_string());
        }

        let numbered: Vec<String> = lines[s_idx..e_idx]
            .iter()
            .enumerate()
            .map(|(i, line)| format!("{}: {}", s_idx + i + 1, line))
            .collect();
        Ok(numbered.join("\n"))
    }

    async fn tool_write_file(&self, args: &Value) -> Result<String> {
        let path_str = req_str(args, "path")?;
        let content = req_str(args, "content")?;
        let path = self.resolve_path(path_str)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&path, content.as_bytes())
            .await
            .with_context(|| format!("Cannot write {}", path.display()))?;
        Ok(format!("Wrote {} bytes to {}", content.len(), path.display()))
    }

    async fn tool_edit_file(&self, args: &Value) -> Result<String> {
        let path_str = req_str(args, "path")?;
        let target = req_str(args, "target")?;
        let replacement = req_str(args, "replacement")?;
        let path = self.resolve_path(path_str)?;

        let existing = tokio::fs::read_to_string(&path)
            .await
            .with_context(|| format!("Cannot read {}", path.display()))?;
        let matches = existing.matches(target).count();
        if matches == 0 {
            return Err(anyhow!("Target text not found in {}", path.display()));
        }
        if matches > 1 {
            return Err(anyhow!(
                "Target text matched {matches} times in {}; provide a more specific target",
                path.display()
            ));
        }

        let updated = existing.replacen(target, replacement, 1);
        tokio::fs::write(&path, updated.as_bytes()).await?;
        Ok(format!("Updated {}", path.display()))
    }

    async fn tool_list_dir(&self, args: &Value) -> Result<String> {
        let raw_path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let path = self.resolve_path(raw_path)?;
        let mut rd = tokio::fs::read_dir(&path)
            .await
            .with_context(|| format!("Cannot list {}", path.display()))?;
        let mut items = Vec::new();
        while let Some(entry) = rd.next_entry().await? {
            let meta = entry.metadata().await.ok();
            let kind = if meta.as_ref().is_some_and(|m| m.is_dir()) {
                "dir"
            } else {
                "file"
            };
            let size = meta.map(|m| m.len()).unwrap_or(0);
            items.push(format!("{kind}\t{size}\t{}", entry.file_name().to_string_lossy()));
        }
        items.sort();
        if items.is_empty() {
            Ok("(empty directory)".to_string())
        } else {
            Ok(items.join("\n"))
        }
    }

    async fn tool_run_shell(&self, args: &Value) -> Result<String> {
        let command = req_str(args, "command")?;
        let cwd = if let Some(c) = args.get("cwd").and_then(|v| v.as_str()) {
            self.resolve_path(c)?
        } else {
            fs::create_dir_all(&self.config.workspace_dir).ok();
            self.config.workspace_dir.clone()
        };

        let secs = args
            .get("timeout_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(self.config.shell_timeout_secs)
            .clamp(1, 120);

        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(command)
            .current_dir(&cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = cmd.spawn().context("Failed spawning sh")?;
        let output = timeout(Duration::from_secs(secs), child.wait_with_output())
            .await
            .map_err(|_| anyhow!("Shell command timed out after {secs}s"))??;

        let code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

        let mut parts = vec![format!("exit_code: {code}")];
        if !stdout.is_empty() {
            parts.push(format!("stdout:\n{stdout}"));
        }
        if !stderr.is_empty() {
            parts.push(format!("stderr:\n{stderr}"));
        }
        Ok(parts.join("\n\n"))
    }

    async fn tool_web_fetch(&self, args: &Value) -> Result<String> {
        let url = req_str(args, "url")?;
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(anyhow!("URL must start with http:// or https://"));
        }
        let max_chars = args
            .get("max_chars")
            .and_then(|v| v.as_u64())
            .unwrap_or(6000)
            .min(MAX_OUTPUT_CHARS as u64) as usize;

        let resp = self.http.get(url).send().await?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!("HTTP {status}"));
        }
        Ok(truncate_chars(&body, max_chars))
    }

    async fn tool_lmem(&self, args: &Value, subcmd: &str) -> Result<String> {
        let bin = find_lmem_binary();
        let mut cmd = Command::new(&bin);
        match subcmd {
            "recall" => {
                let q = req_str(args, "query")?;
                cmd.args(["recall", q, "--global", "--multi-hop"]);
            }
            "answer" => {
                let q = req_str(args, "question")?;
                cmd.args(["answer", q, "--global"]);
            }
            "remember" => {
                let content = req_str(args, "content")?;
                cmd.args(["remember", content, "--global"]);
            }
            _ => return Err(anyhow!("Unsupported lmem subcommand {subcmd}")),
        }

        let output = timeout(Duration::from_secs(12), cmd.output())
            .await
            .map_err(|_| anyhow!("lmem timed out after 12s"))?
            .with_context(|| format!("Failed executing LightMem binary '{bin}'"))?;

        let out = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            return Err(anyhow!("lmem failed: {err}\n{out}"));
        }
        if out.is_empty() {
            Ok("No memories found matching query.".to_string())
        } else {
            Ok(out)
        }
    }
}

/// Optional fast pre-flight recall from LightMem (`--json`, 1.5s cap).
pub async fn auto_recall_lmem(prompt: &str) -> String {
    if prompt.trim().len() < 3 {
        return String::new();
    }
    let bin = find_lmem_binary();
    let fut = Command::new(&bin)
        .args(["recall", prompt.trim(), "--limit", "2", "--global", "--json"])
        .output();
    let Ok(Ok(output)) = timeout(Duration::from_millis(1500), fut).await else {
        return String::new();
    };
    if !output.status.success() {
        return String::new();
    }
    let Ok(items) = serde_json::from_slice::<Vec<Value>>(&output.stdout) else {
        return String::new();
    };
    let mut hits = Vec::new();
    for item in items {
        let score = item.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let mem = item.get("memory");
        let content = mem
            .and_then(|m| m.get("content"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let cat = mem
            .and_then(|m| m.get("category"))
            .and_then(|v| v.as_str())
            .unwrap_or("memory");
        if score >= 0.35 && !content.is_empty() {
            hits.push(format!("- [{cat}] {content}"));
        }
    }
    if hits.is_empty() {
        String::new()
    } else {
        format!("<relevant_memories>\n{}\n</relevant_memories>", hits.join("\n"))
    }
}

/// Strict schema validator checking object shape, required keys, and JSON primitive types.
pub fn validate_against_schema(schema: &Value, args: &Value) -> Result<(), String> {
    let Some(obj) = args.as_object() else {
        return Err("arguments must be a JSON object".to_string());
    };

    if let Some(req) = schema.get("required").and_then(|v| v.as_array()) {
        for key_val in req {
            if let Some(key) = key_val.as_str() {
                match obj.get(key) {
                    None | Some(Value::Null) => {
                        return Err(format!("missing required parameter '{key}'"));
                    }
                    Some(Value::String(s)) if s.trim().is_empty() => {
                        return Err(format!("required parameter '{key}' cannot be empty"));
                    }
                    _ => {}
                }
            }
        }
    }

    if let Some(props) = schema.get("properties").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let Some(prop_schema) = props.get(k) else {
                continue;
            };
            if v.is_null() {
                continue;
            }
            if let Some(expected_type) = prop_schema.get("type").and_then(|t| t.as_str()) {
                let ok = match expected_type {
                    "string" => v.is_string(),
                    "integer" => v.is_i64() || v.is_u64(),
                    "number" => v.is_number(),
                    "boolean" => v.is_boolean(),
                    "array" => v.is_array(),
                    "object" => v.is_object(),
                    _ => true,
                };
                if !ok {
                    return Err(format!("parameter '{k}' must be of type '{expected_type}'"));
                }
            }
        }
    }

    Ok(())
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Missing string parameter '{key}'"))
}

fn find_lmem_binary() -> String {
    if let Ok(explicit) = std::env::var("LIGHTBOT_LMEM_BIN") {
        if !explicit.trim().is_empty() {
            return explicit;
        }
    }
    if let Some(home) = dirs::home_dir() {
        for rel in [".local/bin/lmem", ".lightmem/bin/lmem"] {
            let p = home.join(rel);
            if p.is_file() {
                return p.display().to_string();
            }
        }
    }
    "lmem".to_string()
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let truncated: String = s.chars().take(max_chars).collect();
    format!("{truncated}\n...[truncated]")
}

fn tool_def(name: &str, description: &str, parameters: Value) -> ToolDefinition {
    ToolDefinition {
        kind: "function".to_string(),
        function: ToolFunctionDef {
            name: name.to_string(),
            description: description.to_string(),
            parameters,
        },
    }
}

pub fn native_tool_definitions() -> Vec<ToolDefinition> {
    vec![
        tool_def(
            "read_file",
            "Read lines from a text file on disk.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "File path"},
                    "start_line": {"type": "integer", "description": "1-based start line"},
                    "end_line": {"type": "integer", "description": "1-based end line"}
                },
                "required": ["path"]
            }),
        ),
        tool_def(
            "write_file",
            "Write or overwrite a text file on disk.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "File path"},
                    "content": {"type": "string", "description": "Full file content"}
                },
                "required": ["path", "content"]
            }),
        ),
        tool_def(
            "edit_file",
            "Replace one exact matching block in a file.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "File path"},
                    "target": {"type": "string", "description": "Exact existing text to replace"},
                    "replacement": {"type": "string", "description": "New replacement text"}
                },
                "required": ["path", "target", "replacement"]
            }),
        ),
        tool_def(
            "list_dir",
            "List files and subdirectories inside a directory.",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Directory path (defaults to workspace)"}
                }
            }),
        ),
        tool_def(
            "run_shell",
            "Execute a shell command on the host with a timeout.",
            json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "Shell command to execute"},
                    "cwd": {"type": "string", "description": "Optional working directory"},
                    "timeout_secs": {"type": "integer", "description": "Timeout in seconds (1-120)"}
                },
                "required": ["command"]
            }),
        ),
        tool_def(
            "web_fetch",
            "Fetch text content from an HTTP/HTTPS URL.",
            json!({
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "HTTP or HTTPS URL"},
                    "max_chars": {"type": "integer", "description": "Maximum response characters"}
                },
                "required": ["url"]
            }),
        ),
        tool_def(
            "lmem_recall",
            "Search LightMem persistent memory using hybrid recall and multi-hop links.",
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Search query"}
                },
                "required": ["query"]
            }),
        ),
        tool_def(
            "lmem_answer",
            "Ask LightMem to extract a direct grounded answer from stored memories.",
            json!({
                "type": "object",
                "properties": {
                    "question": {"type": "string", "description": "Natural language question"}
                },
                "required": ["question"]
            }),
        ),
        tool_def(
            "lmem_remember",
            "Save a confirmed fact to LightMem. Only call when user explicitly confirms.",
            json!({
                "type": "object",
                "properties": {
                    "content": {"type": "string", "description": "Fact to persist"}
                },
                "required": ["content"]
            }),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn validates_required_and_types() {
        let schema = json!({
            "type": "object",
            "properties": {
                "recipient": {"type": "string"},
                "limit": {"type": "integer"}
            },
            "required": ["recipient"]
        });

        assert!(validate_against_schema(&schema, &json!({"recipient": "dad", "limit": 5})).is_ok());
        assert!(validate_against_schema(&schema, &json!({})).is_err());
        assert!(validate_against_schema(&schema, &json!({"recipient": ""})).is_err());
        assert!(validate_against_schema(&schema, &json!({"recipient": "dad", "limit": "five"})).is_err());
    }

    #[tokio::test]
    async fn enforces_workspace_restriction() {
        let dir = tempdir().unwrap();
        let mut cfg = AppConfig::default();
        cfg.workspace_dir = dir.path().to_path_buf();
        cfg.restrict_workspace = true;

        let reg = ToolRegistry::new(cfg, Arc::new(McpManager::default())).unwrap();
        let err = reg.execute("read_file", json!({"path": "/etc/hosts"})).await;
        assert!(err.contains("outside restricted workspace"));
    }
}

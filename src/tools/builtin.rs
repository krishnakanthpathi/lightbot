//! Built-in Antigravity-style tools scoped cleanly to the configured workspace.

use crate::tools::diff::{count_line_changes, FileSnapshotChange};
use chrono::{Local, Utc};
use reqwest::Client;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

const MAX_READ_LINES: usize = 400;
const MAX_READ_BYTES: usize = 32 * 1024;
const MAX_COMMAND_BYTES: usize = 16 * 1024;
const MAX_WEB_BYTES: usize = 512 * 1024;
const IGNORED_DIRS: &[&str] = &[".git", "node_modules", "target", ".next", "dist", "__pycache__"];

/// Static metadata for each built-in tool shown in Settings -> Tools and sent to LLMs.
#[derive(Debug, Clone, Serialize)]
pub struct BuiltinToolSpec {
    pub name: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub mutating: bool,
    pub default_enabled: bool,
    pub parameters: Value,
}

/// Returns all built-in tools in display order.
pub fn builtin_specs() -> Vec<BuiltinToolSpec> {
    vec![
        BuiltinToolSpec {
            name: "read_file",
            category: "Files",
            title: "Read File",
            description: "Read file contents by line range inside the configured workspace.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Relative or workspace-scoped file path." },
                    "start_line": { "type": "integer", "description": "Optional 1-based start line." },
                    "end_line": { "type": "integer", "description": "Optional 1-based inclusive end line." }
                },
                "required": ["path"]
            }),
        },
        BuiltinToolSpec {
            name: "list_dir",
            category: "Files",
            title: "List Directory",
            description: "List files and folders inside a workspace directory.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Directory path (defaults to workspace root '.')." },
                    "max_depth": { "type": "integer", "description": "Traversal depth from 1 to 4 (default 2)." }
                }
            }),
        },
        BuiltinToolSpec {
            name: "find_files",
            category: "Files",
            title: "Find Files",
            description: "Find files in the workspace matching a glob pattern or substring.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Glob (e.g. '*.rs', '**/Settings*') or filename substring." },
                    "path": { "type": "string", "description": "Optional subdirectory to search within." },
                    "max_results": { "type": "integer", "description": "Maximum files to return (default 50, max 200)." }
                },
                "required": ["pattern"]
            }),
        },
        BuiltinToolSpec {
            name: "grep_search",
            category: "Files",
            title: "Grep Search",
            description: "Search for text across workspace files with matching line numbers.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Text substring to find." },
                    "path": { "type": "string", "description": "Optional file or directory to restrict search." },
                    "case_sensitive": { "type": "boolean", "description": "Match exact casing when true (default false)." },
                    "max_results": { "type": "integer", "description": "Maximum matches to return (default 40, max 150)." }
                },
                "required": ["query"]
            }),
        },
        BuiltinToolSpec {
            name: "write_file",
            category: "Files",
            title: "Write File",
            description: "Create or overwrite a file inside the workspace.",
            mutating: true,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Target file path inside workspace." },
                    "content": { "type": "string", "description": "Full UTF-8 file contents to write." }
                },
                "required": ["path", "content"]
            }),
        },
        BuiltinToolSpec {
            name: "edit_file",
            category: "Files",
            title: "Edit File",
            description: "Replace one exact occurrence of text inside an existing workspace file.",
            mutating: true,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Target file path inside workspace." },
                    "old_text": { "type": "string", "description": "Exact existing snippet to match uniquely." },
                    "new_text": { "type": "string", "description": "Replacement snippet." }
                },
                "required": ["path", "old_text", "new_text"]
            }),
        },
        BuiltinToolSpec {
            name: "run_command",
            category: "Terminal",
            title: "Run Command",
            description: "Execute a shell command inside the workspace with timeout capture.",
            mutating: true,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "Shell command line to run." },
                    "cwd": { "type": "string", "description": "Optional relative working directory inside workspace." },
                    "timeout_secs": { "type": "integer", "description": "Timeout in seconds (default 20, max 60)." }
                },
                "required": ["command"]
            }),
        },
        BuiltinToolSpec {
            name: "fetch_url",
            category: "Web",
            title: "Fetch URL",
            description: "Fetch an HTTP/HTTPS page or JSON endpoint as readable plain text.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "HTTP or HTTPS URL to retrieve." },
                    "max_chars": { "type": "integer", "description": "Maximum characters to return (default 12000, max 32000)." }
                },
                "required": ["url"]
            }),
        },
        BuiltinToolSpec {
            name: "search_web",
            category: "Web",
            title: "Search Web",
            description: "Search the web via DuckDuckGo HTML and return titles, URLs, and snippets.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query string." },
                    "max_results": { "type": "integer", "description": "Number of results (default 5, max 10)." }
                },
                "required": ["query"]
            }),
        },
        BuiltinToolSpec {
            name: "get_datetime",
            category: "Utility",
            title: "Date & Time",
            description: "Get the current local date, time, weekday, timezone offset, and UTC time.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {}
            }),
        },
        BuiltinToolSpec {
            name: "ask_question",
            category: "Utility",
            title: "Ask Question",
            description: "Display an interactive Question Box in chat with 2-5 selectable options (plus an Other input) when requirements or choices are unclear. Supports single-select (`is_multi_select: false`) and multi-select checkboxes (`is_multi_select: true`).",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "questions": {
                        "type": "array",
                        "description": "One or more questions to present in the Question Box.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "question": { "type": "string", "description": "Clear question text for the user." },
                                "options": {
                                    "type": "array",
                                    "items": { "type": "string" },
                                    "description": "2 to 5 concise choices without numbering or 'Other' (the UI adds both)."
                                },
                                "is_multi_select": { "type": "boolean", "description": "Set true to show checkboxes for selecting multiple choices when more than one option can apply (default false)." }
                            },
                            "required": ["question", "options"]
                        }
                    }
                },
                "required": ["questions"]
            }),
        },
        BuiltinToolSpec {
            name: "list_mcp_servers",
            category: "MCP",
            title: "List MCP Servers",
            description: "List configured MCP servers, their connection status, and discovered tools.",
            mutating: false,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {}
            }),
        },
        BuiltinToolSpec {
            name: "add_mcp_server",
            category: "MCP",
            title: "Add MCP Server",
            description: "Register and connect one or more stdio or HTTP MCP servers. Accepts either flat fields (name, command/args or url) or standard mcpServers JSON ({ \"mcpServers\": { ... } } or config_json).",
            mutating: true,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Display name for the MCP server (e.g. 'native-assistant-mcp', 'context7'). Optional when passing mcpServers or config_json." },
                    "transport": { "type": "string", "enum": ["stdio", "http"], "description": "Transport mode ('stdio' or 'http'). Inferred from url/command when omitted." },
                    "type": { "type": "string", "description": "Alias for transport ('stdio', 'http', 'sse', 'streamable-http')." },
                    "command": { "type": "string", "description": "Executable command for stdio transport (e.g. 'uvx', 'npx', 'node')." },
                    "args": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Command arguments for stdio transport."
                    },
                    "env": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Optional environment variables for stdio transport."
                    },
                    "url": { "type": "string", "description": "HTTP or HTTPS endpoint URL for http transport." },
                    "headers": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Optional HTTP headers for http transport."
                    },
                    "mcpServers": {
                        "type": "object",
                        "description": "Standard Claude/Cursor/Antigravity mcpServers map: { \"server-name\": { \"command\": ..., \"args\": [...] } }."
                    },
                    "config_json": {
                        "type": "string",
                        "description": "Raw JSON string containing { \"mcpServers\": { ... } } or a single server config."
                    },
                    "replace": { "type": "boolean", "description": "Update an existing MCP server with the same ID when true (default false)." }
                }
            }),
        },
        BuiltinToolSpec {
            name: "remove_mcp_server",
            category: "MCP",
            title: "Remove MCP Server",
            description: "Remove a configured MCP server by ID or name.",
            mutating: true,
            default_enabled: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Server ID (slug) or name of the MCP server to remove." }
                },
                "required": ["id"]
            }),
        },
    ]
}

pub fn find_builtin_spec(name: &str) -> Option<BuiltinToolSpec> {
    builtin_specs().into_iter().find(|s| s.name == name)
}

/// Output of running a built-in tool, including optional before/after file content for turn diffs.
#[derive(Debug, Clone)]
pub struct ToolExecOutcome {
    pub output: Value,
    pub file_change: Option<FileSnapshotChange>,
}

/// Execute a built-in tool safely within `workspace_root`.
#[allow(dead_code)]
pub async fn execute_builtin(
    name: &str,
    args: &Value,
    workspace_root: &Path,
    http: &Client,
) -> Result<Value, String> {
    execute_builtin_with_diff(name, args, workspace_root, http)
        .await
        .map(|res| res.output)
}

/// Execute a built-in tool safely within `workspace_root`, capturing file snapshots for diff tracking.
pub async fn execute_builtin_with_diff(
    name: &str,
    args: &Value,
    workspace_root: &Path,
    http: &Client,
) -> Result<ToolExecOutcome, String> {
    let wrap = |res: Result<Value, String>| {
        res.map(|output| ToolExecOutcome {
            output,
            file_change: None,
        })
    };
    match name {
        "read_file" => wrap(exec_read_file(args, workspace_root)),
        "list_dir" => wrap(exec_list_dir(args, workspace_root)),
        "find_files" => wrap(exec_find_files(args, workspace_root)),
        "grep_search" => wrap(exec_grep_search(args, workspace_root)),
        "write_file" => exec_write_file(args, workspace_root),
        "edit_file" => exec_edit_file(args, workspace_root),
        "run_command" => wrap(exec_run_command(args, workspace_root).await),
        "fetch_url" => wrap(exec_fetch_url(args, http).await),
        "search_web" => wrap(exec_search_web(args, http).await),
        "get_datetime" => wrap(exec_get_datetime()),
        "ask_question" => Err("ask_question requires interactive UI input".to_string()),
        "list_mcp_servers" | "add_mcp_server" | "remove_mcp_server" => {
            Err("MCP management tools require agent runtime context".to_string())
        }
        other => Err(format!("Unknown built-in tool '{other}'")),
    }
}

fn canonical_root(workspace_root: &Path) -> Result<PathBuf, String> {
    if !workspace_root.exists() {
        fs::create_dir_all(workspace_root)
            .map_err(|e| format!("Failed creating workspace directory: {e}"))?;
    }
    fs::canonicalize(workspace_root)
        .map_err(|e| format!("Invalid workspace directory '{}': {e}", workspace_root.display()))
}

fn resolve_existing_path(raw_path: &str, workspace_root: &Path) -> Result<(PathBuf, PathBuf), String> {
    let clean = raw_path.trim();
    if clean.contains('\0') {
        return Err("Invalid NUL byte in path".to_string());
    }
    let root = canonical_root(workspace_root)?;
    let candidate = if clean.is_empty() || clean == "." {
        root.clone()
    } else {
        let p = Path::new(clean);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        }
    };
    let resolved = fs::canonicalize(&candidate)
        .map_err(|e| format!("Path not found '{}': {e}", candidate.display()))?;
    if !resolved.starts_with(&root) {
        return Err(format!(
            "Access denied: '{}' is outside workspace '{}'",
            raw_path,
            root.display()
        ));
    }
    Ok((root, resolved))
}

fn resolve_write_path(raw_path: &str, workspace_root: &Path) -> Result<(PathBuf, PathBuf), String> {
    let clean = raw_path.trim();
    if clean.is_empty() || clean.contains('\0') {
        return Err("Path cannot be empty".to_string());
    }
    let root = canonical_root(workspace_root)?;
    let p = Path::new(clean);
    let candidate = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };

    if candidate.exists() {
        let resolved = fs::canonicalize(&candidate)
            .map_err(|e| format!("Failed resolving '{}': {e}", candidate.display()))?;
        if !resolved.starts_with(&root) {
            return Err(format!("Access denied: '{}' escapes workspace", raw_path));
        }
        return Ok((root, resolved));
    }

    let mut existing = candidate.as_path();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            return Err(format!("Invalid target path '{}'", raw_path));
        };
        if name == ".." {
            return Err(format!("Access denied: parent traversal '..' not allowed in '{}'", raw_path));
        }
        suffix.push(name.to_os_string());
        existing = existing
            .parent()
            .ok_or_else(|| format!("Invalid parent for '{}'", raw_path))?;
    }

    for part in candidate.components() {
        if matches!(part, Component::ParentDir) {
            return Err(format!("Access denied: '..' is not allowed in write path '{}'", raw_path));
        }
    }

    let canon_ancestor = fs::canonicalize(existing)
        .map_err(|e| format!("Failed resolving ancestor '{}': {e}", existing.display()))?;
    if !canon_ancestor.starts_with(&root) {
        return Err(format!(
            "Access denied: '{}' escapes workspace '{}'",
            raw_path,
            root.display()
        ));
    }
    let mut full = canon_ancestor;
    for part in suffix.into_iter().rev() {
        full.push(part);
    }
    Ok((root, full))
}

fn rel_display(root: &Path, target: &Path) -> String {
    target
        .strip_prefix(root)
        .map(|p| {
            let s = p.to_string_lossy().replace('\\', "/");
            if s.is_empty() { ".".to_string() } else { s }
        })
        .unwrap_or_else(|_| target.display().to_string())
}

fn exec_read_file(args: &Value, workspace_root: &Path) -> Result<Value, String> {
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing required string parameter 'path'".to_string())?;
    let (root, path) = resolve_existing_path(path_str, workspace_root)?;
    if !path.is_file() {
        return Err(format!("'{}' is not a file", rel_display(&root, &path)));
    }
    let raw = fs::read(&path).map_err(|e| format!("Failed reading file: {e}"))?;
    let text = String::from_utf8(raw)
        .map_err(|_| format!("File '{}' is binary or not valid UTF-8", rel_display(&root, &path)))?;

    let lines: Vec<&str> = text.lines().collect();
    let total_lines = lines.len();
    let start = args
        .get("start_line")
        .and_then(Value::as_u64)
        .map(|v| (v as usize).max(1))
        .unwrap_or(1);
    let req_end = args
        .get("end_line")
        .and_then(Value::as_u64)
        .map(|v| (v as usize).max(start))
        .unwrap_or_else(|| start.saturating_add(MAX_READ_LINES - 1));
    let end = req_end.min(start.saturating_add(MAX_READ_LINES - 1)).min(total_lines);

    let mut snippet = String::new();
    let mut truncated = false;
    if total_lines > 0 && start <= total_lines {
        for (idx, line) in lines[start - 1..end].iter().enumerate() {
            let formatted = format!("{}: {}\n", start + idx, line);
            if snippet.len() + formatted.len() > MAX_READ_BYTES {
                truncated = true;
                break;
            }
            snippet.push_str(&formatted);
        }
        if end < total_lines {
            truncated = true;
        }
    }

    Ok(json!({
        "path": rel_display(&root, &path),
        "total_lines": total_lines,
        "start_line": start,
        "end_line": end,
        "truncated": truncated,
        "content": snippet,
    }))
}

fn exec_list_dir(args: &Value, workspace_root: &Path) -> Result<Value, String> {
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or(".");
    let max_depth = args
        .get("max_depth")
        .and_then(Value::as_u64)
        .map(|d| (d as usize).clamp(1, 4))
        .unwrap_or(2);
    let (root, dir) = resolve_existing_path(raw_path, workspace_root)?;
    if !dir.is_dir() {
        return Err(format!("'{}' is not a directory", rel_display(&root, &dir)));
    }

    let mut entries = Vec::new();
    let mut queue = VecDeque::new();
    queue.push_back((dir.clone(), 0usize));

    while let Some((cur, depth)) = queue.pop_front() {
        if depth >= max_depth || entries.len() >= 250 {
            continue;
        }
        let Ok(read_dir) = fs::read_dir(&cur) else {
            continue;
        };
        let mut children: Vec<_> = read_dir.filter_map(|e| e.ok()).collect();
        children.sort_by_key(|a| a.file_name());
        for child in children {
            if entries.len() >= 250 {
                break;
            }
            let name = child.file_name().to_string_lossy().to_string();
            let path = child.path();
            let is_dir = path.is_dir();
            if is_dir && IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            let size = if is_dir {
                0
            } else {
                child.metadata().map(|m| m.len()).unwrap_or(0)
            };
            entries.push(json!({
                "path": rel_display(&root, &path),
                "kind": if is_dir { "dir" } else { "file" },
                "size": size,
            }));
            if is_dir {
                queue.push_back((path, depth + 1));
            }
        }
    }

    Ok(json!({
        "directory": rel_display(&root, &dir),
        "count": entries.len(),
        "entries": entries,
    }))
}

fn exec_find_files(args: &Value, workspace_root: &Path) -> Result<Value, String> {
    let pattern = args
        .get("pattern")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required string parameter 'pattern'".to_string())?;
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or(".");
    let max_results = args
        .get("max_results")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, 200))
        .unwrap_or(50);

    let (root, base) = resolve_existing_path(raw_path, workspace_root)?;
    let mut files = Vec::new();
    collect_files(&base, &mut |file| {
        if files.len() >= max_results {
            return false;
        }
        let rel = rel_display(&root, file);
        let file_name = file.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if pattern_matches(pattern, &rel, file_name) {
            files.push(rel);
        }
        files.len() < max_results
    });

    Ok(json!({
        "pattern": pattern,
        "count": files.len(),
        "files": files,
    }))
}

fn exec_grep_search(args: &Value, workspace_root: &Path) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required string parameter 'query'".to_string())?;
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or(".");
    let case_sensitive = args
        .get("case_sensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let max_results = args
        .get("max_results")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, 150))
        .unwrap_or(40);

    let (root, base) = resolve_existing_path(raw_path, workspace_root)?;
    let needle = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };

    let mut matches = Vec::new();
    let mut inspect_file = |file: &Path| {
        if matches.len() >= max_results {
            return false;
        }
        let Ok(meta) = fs::metadata(file) else {
            return true;
        };
        if meta.len() > 1_000_000 {
            return true;
        }
        let Ok(bytes) = fs::read(file) else {
            return true;
        };
        if bytes.contains(&0) {
            return true;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return true;
        };
        let rel = rel_display(&root, file);
        for (idx, line) in text.lines().enumerate() {
            let hit = if case_sensitive {
                line.contains(&needle)
            } else {
                line.to_lowercase().contains(&needle)
            };
            if hit {
                let preview: String = line.chars().take(240).collect();
                matches.push(json!({
                    "file": rel,
                    "line": idx + 1,
                    "text": preview,
                }));
                if matches.len() >= max_results {
                    return false;
                }
            }
        }
        true
    };

    if base.is_file() {
        inspect_file(&base);
    } else {
        collect_files(&base, &mut inspect_file);
    }

    Ok(json!({
        "query": query,
        "count": matches.len(),
        "matches": matches,
    }))
}

fn exec_write_file(args: &Value, workspace_root: &Path) -> Result<ToolExecOutcome, String> {
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing required string parameter 'path'".to_string())?;
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing required string parameter 'content'".to_string())?;
    let (root, target) = resolve_write_path(path_str, workspace_root)?;
    let before = if target.is_file() {
        fs::read_to_string(&target).ok()
    } else {
        None
    };
    let action = if before.is_some() { "edited" } else { "created" };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating parent directories: {e}"))?;
    }
    fs::write(&target, content).map_err(|e| format!("Failed writing file: {e}"))?;
    let rel = rel_display(&root, &target);
    let (added, deleted) = count_line_changes(before.as_deref(), content);
    Ok(ToolExecOutcome {
        output: json!({
            "path": rel,
            "action": action,
            "added": added,
            "deleted": deleted,
            "bytes_written": content.len(),
            "lines": content.lines().count(),
        }),
        file_change: Some(FileSnapshotChange {
            path: rel,
            action: action.to_string(),
            before,
            after: content.to_string(),
        }),
    })
}

fn exec_edit_file(args: &Value, workspace_root: &Path) -> Result<ToolExecOutcome, String> {
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing required string parameter 'path'".to_string())?;
    let old_text = args
        .get("old_text")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required non-empty 'old_text'".to_string())?;
    let new_text = args
        .get("new_text")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing required string 'new_text'".to_string())?;

    let (root, target) = resolve_existing_path(path_str, workspace_root)?;
    if !target.is_file() {
        return Err(format!("'{}' is not a file", rel_display(&root, &target)));
    }
    let current = fs::read_to_string(&target).map_err(|e| format!("Failed reading file: {e}"))?;
    let count = current.matches(old_text).count();
    if count == 0 {
        return Err(format!(
            "Target text not found in '{}'",
            rel_display(&root, &target)
        ));
    }
    if count > 1 {
        return Err(format!(
            "Target text matched {count} times in '{}'; provide more context so it matches uniquely",
            rel_display(&root, &target)
        ));
    }
    let updated = current.replacen(old_text, new_text, 1);
    fs::write(&target, &updated).map_err(|e| format!("Failed writing edited file: {e}"))?;
    let rel = rel_display(&root, &target);
    let (added, deleted) = count_line_changes(Some(&current), &updated);
    Ok(ToolExecOutcome {
        output: json!({
            "path": rel,
            "action": "edited",
            "added": added,
            "deleted": deleted,
            "replaced": 1,
        }),
        file_change: Some(FileSnapshotChange {
            path: rel,
            action: "edited".to_string(),
            before: Some(current),
            after: updated,
        }),
    })
}

async fn exec_run_command(args: &Value, workspace_root: &Path) -> Result<Value, String> {
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required string parameter 'command'".to_string())?;
    let cwd_raw = args.get("cwd").and_then(Value::as_str).unwrap_or(".");
    let timeout_secs = args
        .get("timeout_secs")
        .and_then(Value::as_u64)
        .map(|s| s.clamp(1, 60))
        .unwrap_or(20);

    let (root, cwd) = resolve_existing_path(cwd_raw, workspace_root)?;
    if !cwd.is_dir() {
        return Err(format!("cwd '{}' is not a directory", rel_display(&root, &cwd)));
    }

    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.current_dir(&cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let output = timeout(Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| format!("Command timed out after {timeout_secs}s"))?
        .map_err(|e| format!("Failed executing command: {e}"))?;

    let exit_code = output.status.code().unwrap_or(-1);
    let stdout = truncate_utf8(&String::from_utf8_lossy(&output.stdout), MAX_COMMAND_BYTES);
    let stderr = truncate_utf8(&String::from_utf8_lossy(&output.stderr), MAX_COMMAND_BYTES);

    Ok(json!({
        "command": command,
        "cwd": rel_display(&root, &cwd),
        "exit_code": exit_code,
        "stdout": stdout,
        "stderr": stderr,
    }))
}

async fn exec_fetch_url(args: &Value, http: &Client) -> Result<Value, String> {
    let url_str = args
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required string parameter 'url'".to_string())?;
    let parsed = reqwest::Url::parse(url_str).map_err(|e| format!("Invalid URL '{url_str}': {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!(
            "Unsupported URL scheme '{}': only http and https are allowed",
            parsed.scheme()
        ));
    }
    let max_chars = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(500, 32_000))
        .unwrap_or(12_000);

    let resp = http
        .get(parsed.clone())
        .header(reqwest::header::USER_AGENT, "LightBot/0.1 (+https://github.com/krishnakanthpathi/lightbot)")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Failed fetching '{url_str}': {e}"))?;
    let status = resp.status();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading response body: {e}"))?;
    let clipped = &bytes[..bytes.len().min(MAX_WEB_BYTES)];
    let raw = String::from_utf8_lossy(clipped).to_string();

    let text = if content_type.contains("html") || raw.trim_start().starts_with('<') {
        strip_html_to_text(&raw)
    } else {
        raw
    };
    let final_text = truncate_chars(&text, max_chars);

    Ok(json!({
        "url": url_str,
        "status": status.as_u16(),
        "content_type": content_type,
        "content": final_text,
    }))
}

async fn exec_search_web(args: &Value, http: &Client) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required string parameter 'query'".to_string())?;
    let max_results = args
        .get("max_results")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, 10))
        .unwrap_or(5);

    let resp = http
        .get("https://html.duckduckgo.com/html/")
        .query(&[("q", query)])
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (compatible; LightBot/0.1)",
        )
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Web search request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Web search returned HTTP {}", resp.status()));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading search results: {e}"))?;
    let results = parse_ddg_html_results(&html, max_results);

    Ok(json!({
        "query": query,
        "count": results.len(),
        "results": results,
    }))
}

fn exec_get_datetime() -> Result<Value, String> {
    let local = Local::now();
    let utc = Utc::now();
    Ok(json!({
        "local_iso": local.to_rfc3339(),
        "utc_iso": utc.to_rfc3339(),
        "date": local.format("%Y-%m-%d").to_string(),
        "time": local.format("%H:%M:%S").to_string(),
        "weekday": local.format("%A").to_string(),
        "timezone_offset": local.format("%:z").to_string(),
    }))
}

fn collect_files<F>(dir: &Path, visitor: &mut F) -> bool
where
    F: FnMut(&Path) -> bool,
{
    let Ok(read_dir) = fs::read_dir(dir) else {
        return true;
    };
    let mut entries: Vec<_> = read_dir.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if path.is_dir() {
            if IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            if !collect_files(&path, visitor) {
                return false;
            }
        } else if path.is_file() && !visitor(&path) {
            return false;
        }
    }
    true
}

fn pattern_matches(pattern: &str, rel_path: &str, file_name: &str) -> bool {
    let has_wild = pattern.contains('*') || pattern.contains('?');
    if !has_wild {
        let p = pattern.to_lowercase();
        return rel_path.to_lowercase().contains(&p);
    }
    if pattern.contains('/') {
        wildcard_match(pattern, rel_path)
    } else {
        wildcard_match(pattern, file_name) || wildcard_match(pattern, rel_path)
    }
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let mut dp = vec![vec![false; t.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 1..=p.len() {
        if p[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=p.len() {
        for j in 1..=t.len() {
            if p[i - 1] == '*' {
                dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
            } else if p[i - 1] == '?' || p[i - 1] == t[j - 1] {
                dp[i][j] = dp[i - 1][j - 1];
            }
        }
    }
    dp[p.len()][t.len()]
}

pub fn strip_html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut cleaned = String::with_capacity(html.len());
    let mut i = 0;
    while i < html.len() {
        if lower[i..].starts_with("<script") {
            if let Some(end) = lower[i..].find("</script>") {
                i += end + "</script>".len();
                continue;
            }
        } else if lower[i..].starts_with("<style") {
            if let Some(end) = lower[i..].find("</style>") {
                i += end + "</style>".len();
                continue;
            }
        } else if lower[i..].starts_with("<noscript") {
            if let Some(end) = lower[i..].find("</noscript>") {
                i += end + "</noscript>".len();
                continue;
            }
        }

        let Some(ch) = html[i..].chars().next() else {
            break;
        };
        if ch == '<' {
            if let Some(rel_end) = html[i..].find('>') {
                let tag = lower[i + 1..i + rel_end].trim();
                let tag_name = tag.trim_start_matches('/').split_whitespace().next().unwrap_or("");
                if matches!(
                    tag_name,
                    "p" | "div" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "section" | "article"
                ) {
                    cleaned.push('\n');
                }
                i += rel_end + 1;
                continue;
            }
        }
        cleaned.push(ch);
        i += ch.len_utf8();
    }

    let decoded = decode_basic_entities(&cleaned);
    let mut out = String::new();
    let mut blank_run = 0usize;
    for line in decoded.lines() {
        let collapsed: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            out.push_str(&collapsed);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn decode_basic_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}

fn parse_ddg_html_results(html: &str, max_results: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let marker = "class=\"result__a\"";
    let mut cursor = 0usize;
    while out.len() < max_results {
        let Some(pos) = html[cursor..].find(marker) else {
            break;
        };
        let anchor_start = html[..cursor + pos].rfind("<a").unwrap_or(cursor + pos);
        let after = &html[anchor_start..];
        let Some(tag_end) = after.find('>') else {
            cursor += pos + marker.len();
            continue;
        };
        let open_tag = &after[..tag_end];
        let raw_href = extract_attr(open_tag, "href").unwrap_or_default();
        let url = unwrap_ddg_url(&raw_href);

        let rest = &after[tag_end + 1..];
        let close_pos = rest.find("</a>").unwrap_or(0);
        let title = strip_html_to_text(&rest[..close_pos]);

        let snippet = rest
            .find("class=\"result__snippet\"")
            .and_then(|s_idx| {
                let s_after = &rest[s_idx..];
                let gt = s_after.find('>')?;
                let inner = &s_after[gt + 1..];
                let end = inner.find("</a>").or_else(|| inner.find("</td>")).or_else(|| inner.find("</div>"))?;
                Some(strip_html_to_text(&inner[..end]))
            })
            .unwrap_or_default();

        if !title.is_empty() && !url.is_empty() {
            out.push(json!({
                "title": title,
                "url": url,
                "snippet": snippet,
            }));
        }
        cursor = anchor_start + tag_end + 1;
    }
    out
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let pat = format!("{attr}=\"");
    let idx = tag.find(&pat)?;
    let rest = &tag[idx + pat.len()..];
    let end = rest.find('"')?;
    Some(decode_basic_entities(&rest[..end]))
}

fn unwrap_ddg_url(raw: &str) -> String {
    if let Ok(parsed) = reqwest::Url::parse(&format!("https://duckduckgo.com{raw}")) {
        if let Some((_, val)) = parsed.query_pairs().find(|(k, _)| k == "uddg") {
            return val.into_owned();
        }
    }
    raw.to_string()
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n...[truncated]", &s[..end])
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let prefix: String = s.chars().take(max_chars).collect();
    format!("{prefix}\n...[truncated]")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn blocks_workspace_escapes_and_supports_file_tools() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let http = Client::new();

        // Escape attempts fail
        let escape = execute_builtin("read_file", &json!({ "path": "../secret.txt" }), root, &http)
            .await
            .unwrap_err();
        assert!(escape.contains("outside workspace") || escape.contains("not found"));

        let write_escape = execute_builtin(
            "write_file",
            &json!({ "path": "../escape.txt", "content": "nope" }),
            root,
            &http,
        )
        .await
        .unwrap_err();
        assert!(write_escape.contains("Access denied"));

        // Write -> read -> edit -> grep -> find -> list_dir
        execute_builtin(
            "write_file",
            &json!({ "path": "src/demo.txt", "content": "alpha\nbeta\ngamma\n" }),
            root,
            &http,
        )
        .await
        .unwrap();

        let read_res = execute_builtin(
            "read_file",
            &json!({ "path": "src/demo.txt", "start_line": 2, "end_line": 3 }),
            root,
            &http,
        )
        .await
        .unwrap();
        assert_eq!(read_res["content"], "2: beta\n3: gamma\n");

        execute_builtin(
            "edit_file",
            &json!({ "path": "src/demo.txt", "old_text": "beta", "new_text": "BETA_UPDATED" }),
            root,
            &http,
        )
        .await
        .unwrap();

        let grep_res = execute_builtin(
            "grep_search",
            &json!({ "query": "BETA_UPDATED" }),
            root,
            &http,
        )
        .await
        .unwrap();
        assert_eq!(grep_res["count"], 1);
        assert_eq!(grep_res["matches"][0]["line"], 2);

        let find_res = execute_builtin(
            "find_files",
            &json!({ "pattern": "*.txt" }),
            root,
            &http,
        )
        .await
        .unwrap();
        assert_eq!(find_res["files"], json!(["src/demo.txt"]));

        let dt = execute_builtin("get_datetime", &json!({}), root, &http)
            .await
            .unwrap();
        assert!(dt["local_iso"].as_str().unwrap().contains('T'));
    }

    #[tokio::test]
    async fn runs_command_and_strips_html_safely() {
        let dir = tempdir().unwrap();
        let http = Client::new();

        let out = execute_builtin(
            "run_command",
            &json!({ "command": "echo lightbot-ok" }),
            dir.path(),
            &http,
        )
        .await
        .unwrap();
        assert_eq!(out["exit_code"], 0);
        assert!(out["stdout"].as_str().unwrap().contains("lightbot-ok"));

        let err = execute_builtin(
            "fetch_url",
            &json!({ "url": "file:///etc/passwd" }),
            dir.path(),
            &http,
        )
        .await
        .unwrap_err();
        assert!(err.contains("only http and https"));

        let stripped = strip_html_to_text(
            "<html><head><style>body{color:red}</style></head><body><h1>Hello</h1><script>alert(1)</script><p>World &amp; Tools</p></body></html>",
        );
        assert_eq!(stripped, "Hello\n\nWorld & Tools");
    }
}

//! Configuration loading for LightBot.
//!
//! Precedence (highest wins):
//! 1. Process environment variables (`OPENAI_*`, `LIGHTBOT_*`)
//! 2. Local `./.env` and `~/.lightbot/.env`
//! 3. `~/.maxi/.env` (fallback for existing local Maxi setup)
//! 4. `~/.lightbot/config.json`
//! 5. Built-in defaults

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Top-level runtime configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub home_dir: PathBuf,
    pub workspace_dir: PathBuf,
    pub bind_addr: String,
    pub openai_base_url: String,
    pub openai_api_key: String,
    pub openai_model: String,
    pub fallback_models: Vec<String>,
    pub temperature: f32,
    pub max_turns: usize,
    pub history_turns: usize,
    pub shell_timeout_secs: u64,
    pub restrict_workspace: bool,
    pub auto_lmem_recall: bool,
    pub max_matched_skills: usize,
    pub system_prompt: String,
    pub mcp_config_path: Option<PathBuf>,
    pub gateways: GatewaysConfig,
}

/// Configuration for outbound/inbound chat gateways.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GatewaysConfig {
    pub whatsapp_mcp_server: String,
    pub discord_mcp_server: String,
    pub telegram_bot_token: String,
    pub telegram_allow_from: Vec<String>,
    pub discord_bot_token: String,
    pub discord_allow_from: Vec<String>,
}

impl Default for GatewaysConfig {
    fn default() -> Self {
        Self {
            whatsapp_mcp_server: "whatsapp-mcp".to_string(),
            discord_mcp_server: "discord-bot-mcp".to_string(),
            telegram_bot_token: String::new(),
            telegram_allow_from: Vec::new(),
            discord_bot_token: String::new(),
            discord_allow_from: Vec::new(),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let home_dir = home.join(".lightbot");
        let workspace_dir = home_dir.join("workspace");
        Self {
            home_dir,
            workspace_dir,
            bind_addr: "127.0.0.1:4849".to_string(),
            openai_base_url: "http://localhost:11434/v1".to_string(),
            openai_api_key: "ollama".to_string(),
            openai_model: "gemma4:31b-cloud".to_string(),
            fallback_models: Vec::new(),
            temperature: 0.2,
            max_turns: 8,
            history_turns: 6,
            shell_timeout_secs: 30,
            restrict_workspace: false,
            auto_lmem_recall: false,
            max_matched_skills: 3,
            system_prompt: DEFAULT_SYSTEM_PROMPT.to_string(),
            mcp_config_path: None,
            gateways: GatewaysConfig::default(),
        }
    }
}

pub const DEFAULT_SYSTEM_PROMPT: &str = "\
You are LightBot, a minimal, accurate, tool-using personal AI assistant.\n\
Rules:\n\
1. Give short, direct answers in plain simple English.\n\
2. Never fabricate file paths, command outputs, or tool results. Use tools to verify.\n\
3. If a tool returns a validation error, fix your arguments and retry.\n\
4. Only store memories with lmem_remember when the user explicitly asks or confirms.\n\
5. If requirements or targets (recipient, path, command impact) are unclear, ask before acting.";

/// Definition of one MCP server inside `mcp_config.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

/// Wrapper supporting both `{"mcpServers": {...}}` and flat `{...}` formats.
#[derive(Debug, Clone, Default, Deserialize)]
struct McpConfigWrapper {
    #[serde(rename = "mcpServers")]
    mcp_servers: Option<HashMap<String, McpServerConfig>>,
    #[serde(flatten)]
    flat: HashMap<String, serde_json::Value>,
}

impl AppConfig {
    /// Load configuration from disk, `.env` files, and process environment.
    pub fn load(config_override: Option<&Path>) -> Result<Self> {
        let mut cfg = Self::default();
        if let Ok(custom_home) = env::var("LIGHTBOT_HOME") {
            let home_path = PathBuf::from(custom_home);
            cfg.home_dir = home_path.clone();
            cfg.workspace_dir = home_path.join("workspace");
        }

        let json_path = config_override
            .map(PathBuf::from)
            .unwrap_or_else(|| cfg.home_dir.join("config.json"));
        if json_path.is_file() {
            let raw = fs::read_to_string(&json_path)
                .with_context(|| format!("Failed reading config {}", json_path.display()))?;
            let parsed: Self = serde_json::from_str(&raw)
                .with_context(|| format!("Invalid JSON in {}", json_path.display()))?;
            cfg = parsed;
        }

        // Load fallback .env files (lowest to highest priority before process env).
        let mut env_map = HashMap::new();
        if let Some(user_home) = dirs::home_dir() {
            merge_env_file(&user_home.join(".maxi").join(".env"), &mut env_map);
        }
        merge_env_file(&cfg.home_dir.join(".env"), &mut env_map);
        merge_env_file(Path::new(".env"), &mut env_map);

        let resolve = |key: &str| -> Option<String> {
            env::var(key)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .or_else(|| env_map.get(key).cloned().filter(|v| !v.trim().is_empty()))
        };

        if let Some(v) = resolve("LIGHTBOT_WORKSPACE") {
            cfg.workspace_dir = PathBuf::from(v);
        }
        if let Some(v) = resolve("LIGHTBOT_BIND") {
            cfg.bind_addr = v;
        }
        if let Some(v) = resolve("OPENAI_BASE_URL") {
            cfg.openai_base_url = v;
        }
        if let Some(v) = resolve("OPENAI_API_KEY") {
            cfg.openai_api_key = v;
        }
        if let Some(v) = resolve("OPENAI_MODEL") {
            cfg.openai_model = v;
        }
        if let Some(v) = resolve("LIGHTBOT_FALLBACK_MODELS") {
            cfg.fallback_models = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = resolve("TELEGRAM_BOT_TOKEN") {
            cfg.gateways.telegram_bot_token = v;
        }
        if let Some(v) = resolve("DISCORD_BOT_TOKEN") {
            cfg.gateways.discord_bot_token = v;
        }
        if let Some(v) = resolve("LIGHTBOT_MCP_CONFIG") {
            cfg.mcp_config_path = Some(PathBuf::from(v));
        }

        Ok(cfg)
    }

    /// Returns the first existing MCP configuration path.
    pub fn resolve_mcp_config_path(&self) -> Option<PathBuf> {
        if let Some(explicit) = &self.mcp_config_path {
            if explicit.is_file() {
                return Some(explicit.clone());
            }
        }
        let local_mcp = PathBuf::from("mcp_config.json");
        if local_mcp.is_file() {
            return Some(local_mcp);
        }
        let own_mcp = self.home_dir.join("mcp_config.json");
        if own_mcp.is_file() {
            return Some(own_mcp);
        }
        if let Some(user_home) = dirs::home_dir() {
            let maxi_mcp = user_home.join(".maxi").join("mcp_config.json");
            if maxi_mcp.is_file() {
                return Some(maxi_mcp);
            }
        }
        None
    }

    /// Loads MCP server definitions from the resolved `mcp_config.json`.
    pub fn load_mcp_servers(&self) -> Result<HashMap<String, McpServerConfig>> {
        let Some(path) = self.resolve_mcp_config_path() else {
            return Ok(HashMap::new());
        };
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("Failed reading MCP config {}", path.display()))?;
        let wrapper: McpConfigWrapper = serde_json::from_str(&raw)
            .with_context(|| format!("Invalid JSON in {}", path.display()))?;

        if let Some(servers) = wrapper.mcp_servers {
            return Ok(servers);
        }

        let mut servers = HashMap::new();
        for (name, val) in wrapper.flat {
            if let Ok(srv) = serde_json::from_value::<McpServerConfig>(val) {
                servers.insert(name, srv);
            }
        }
        Ok(servers)
    }

    /// Returns candidate skill directories (workspace skills first, then ~/.maxi/skills).
    pub fn skill_dirs(&self) -> Vec<PathBuf> {
        let mut dirs_out = vec![self.workspace_dir.join("skills")];
        if let Some(user_home) = dirs::home_dir() {
            let maxi_skills = user_home.join(".maxi").join("skills");
            if maxi_skills.is_dir() {
                dirs_out.push(maxi_skills);
            }
        }
        dirs_out
    }

    /// Returns directory for persisted session JSONL files.
    pub fn sessions_dir(&self) -> PathBuf {
        self.home_dir.join("sessions")
    }
}

/// Parse `.env` key=value lines into `out`, skipping comments and blanks.
pub fn merge_env_file(path: &Path, out: &mut HashMap<String, String>) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cleaned = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        let Some((k, v)) = cleaned.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = strip_quotes(v.trim());
        if !key.is_empty() {
            out.insert(key.to_string(), val);
        }
    }
}

fn strip_quotes(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        raw[1..raw.len() - 1].to_string()
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parses_env_file_with_quotes_and_comments() {
        let dir = tempdir().unwrap();
        let env_path = dir.path().join(".env");
        fs::write(
            &env_path,
            "# comment\nOPENAI_MODEL=\"gpt-oss-120b\"\nexport OPENAI_BASE_URL='https://api.groq.com/openai/v1'\nEMPTY=\n",
        )
        .unwrap();

        let mut map = HashMap::new();
        merge_env_file(&env_path, &mut map);
        assert_eq!(map.get("OPENAI_MODEL").unwrap(), "gpt-oss-120b");
        assert_eq!(
            map.get("OPENAI_BASE_URL").unwrap(),
            "https://api.groq.com/openai/v1"
        );
        assert_eq!(map.get("EMPTY").unwrap(), "");
    }

    #[test]
    fn parses_mcp_config_wrapper() {
        let dir = tempdir().unwrap();
        let mcp_path = dir.path().join("mcp_config.json");
        fs::write(
            &mcp_path,
            r#"{"mcpServers":{"whatsapp-mcp":{"command":"python3","args":["server.py"],"env":{"A":"1"}}}}"#,
        )
        .unwrap();

        let mut cfg = AppConfig::default();
        cfg.mcp_config_path = Some(mcp_path);
        let servers = cfg.load_mcp_servers().unwrap();
        assert!(servers.contains_key("whatsapp-mcp"));
        assert_eq!(servers["whatsapp-mcp"].args, vec!["server.py"]);
    }
}

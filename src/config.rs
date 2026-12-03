//! Configuration loading, source tracking, and saving for LightBot.
//!
//! Precedence (highest wins):
//! 1. Process environment variables (`OPENAI_*`, `LIGHTBOT_*`)
//! 2. Local `./.env` and `~/.lightbot/.env`
//! 3. `~/.lightbot/config.json`
//! 4. Built-in defaults

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Configuration for prebuilt tools and external MCP servers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ToolsConfig {
    /// Master toggle enabling tool calling in chat completions.
    pub enabled: bool,
    /// Optional workspace directory override for file & terminal tools.
    pub workspace_root: String,
    /// Maximum tool-call loop steps per chat turn.
    pub max_steps: usize,
    /// Require in-chat approval before running mutating tools (`write_file`, `edit_file`, `run_command`).
    pub confirm_mutations: bool,
    /// Active global permission preset (`request_review`, `default`, `auto`, `turbo`).
    pub permission_preset: String,
    /// Per-prebuilt-tool enable overrides (`tool_name -> enabled`).
    pub builtin_enabled: HashMap<String, bool>,
    /// Configured MCP servers (`stdio` or `http`).
    pub mcp_servers: Vec<McpServerConfig>,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            workspace_root: String::new(),
            max_steps: 8,
            confirm_mutations: true,
            permission_preset: String::new(),
            builtin_enabled: HashMap::new(),
            mcp_servers: Vec::new(),
        }
    }
}

impl ToolsConfig {
    /// Resolve active permission preset, preserving backwards compatibility with `confirm_mutations`.
    pub fn effective_permission_preset(&self) -> String {
        if self.permission_preset.trim().is_empty() {
            if self.confirm_mutations {
                "default".to_string()
            } else {
                "turbo".to_string()
            }
        } else if !self.confirm_mutations {
            "turbo".to_string()
        } else {
            normalize_permission_preset(&self.permission_preset)
        }
    }
}

/// Normalize permission preset identifier to one of `request_review`, `default`, `auto`, or `turbo`.
pub fn normalize_permission_preset(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "request_review" | "review" | "requestreview" => "request_review".to_string(),
        "auto" => "auto".to_string(),
        "turbo" => "turbo".to_string(),
        _ => "default".to_string(),
    }
}

/// Single Model Context Protocol server configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    /// `"stdio"` or `"http"`.
    pub transport: String,
    pub enabled: bool,
    pub command: String,
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
    pub url: String,
    pub headers: HashMap<String, String>,
    /// Per-tool on/off overrides inside this server (`tool_name -> enabled`, defaults to `true`).
    pub tool_enabled: HashMap<String, bool>,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            transport: "stdio".to_string(),
            enabled: true,
            command: String::new(),
            args: Vec::new(),
            env: HashMap::new(),
            url: String::new(),
            headers: HashMap::new(),
            tool_enabled: HashMap::new(),
        }
    }
}

impl McpServerConfig {
    /// Normalize whitespace, infer transport when omitted, and derive a stable slug ID.
    pub fn normalize(&mut self) {
        self.name = self.name.trim().to_string();
        self.command = self.command.trim().to_string();
        self.url = self.url.trim().trim_end_matches('/').to_string();
        self.args = self
            .args
            .iter()
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect();

        let t = self.transport.trim().to_ascii_lowercase();
        self.transport = match t.as_str() {
            "http" | "sse" | "streamable-http" => "http".to_string(),
            "stdio" if !self.url.is_empty() && self.command.is_empty() => "http".to_string(),
            "stdio" => "stdio".to_string(),
            _ if !self.url.is_empty() && self.command.is_empty() => "http".to_string(),
            _ => "stdio".to_string(),
        };

        let raw_id = self.id.trim().to_string();
        let slug = sanitize_slug(if raw_id.is_empty() { &self.name } else { &raw_id });
        self.id = if slug.is_empty() {
            "mcp_server".to_string()
        } else {
            slug
        };
    }

    /// Returns whether a single tool inside this server is active (`true` by default when unset).
    pub fn is_tool_enabled(&self, tool_name: &str) -> bool {
        self.enabled && self.tool_enabled.get(tool_name).copied().unwrap_or(true)
    }
}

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
    pub primary_model_vision: bool,
    pub vision_model: String,
    pub vision_base_url: String,
    pub vision_api_key: String,
    pub voice_model: String,
    pub voice_base_url: String,
    pub voice_api_key: String,
    pub fallback_models: Vec<String>,
    pub temperature: f32,
    pub history_turns: usize,
    pub system_prompt: String,
    pub tools: ToolsConfig,
    #[serde(skip)]
    pub config_source: String,
    #[serde(skip)]
    pub config_file_path: PathBuf,
}

impl Default for AppConfig {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let home_dir = home.join(".lightbot");
        let workspace_dir = home_dir.join("workspace");
        let config_file_path = home_dir.join("config.json");
        Self {
            home_dir,
            workspace_dir,
            bind_addr: "127.0.0.1:4849".to_string(),
            openai_base_url: "http://127.0.0.1:11434/v1".to_string(),
            openai_api_key: "ollama".to_string(),
            openai_model: "llama3.2".to_string(),
            primary_model_vision: false,
            vision_model: String::new(),
            vision_base_url: String::new(),
            vision_api_key: String::new(),
            voice_model: String::new(),
            voice_base_url: String::new(),
            voice_api_key: String::new(),
            fallback_models: Vec::new(),
            temperature: 0.2,
            history_turns: 12,
            system_prompt: DEFAULT_SYSTEM_PROMPT.to_string(),
            tools: ToolsConfig::default(),
            config_source: "defaults".to_string(),
            config_file_path,
        }
    }
}

pub const DEFAULT_SYSTEM_PROMPT: &str = "\
You are LightBot, a minimal, clear AI assistant.\n\
Give short, direct answers in plain simple English unless asked for more detail.\n\
When requirements or important choices are unclear, call `ask_question` with 2-4 clear options instead of guessing; set `is_multi_select: true` when multiple options can apply.";

impl AppConfig {
    /// Load configuration from disk, `.env` files, and process environment.
    pub fn load(config_override: Option<&Path>) -> Result<Self> {
        let mut cfg = Self::default();
        if let Ok(custom_home) = env::var("LIGHTBOT_HOME") {
            let home_path = PathBuf::from(custom_home);
            cfg.home_dir = home_path.clone();
            cfg.workspace_dir = home_path.join("workspace");
            cfg.config_file_path = home_path.join("config.json");
        }

        let json_path = config_override
            .map(PathBuf::from)
            .unwrap_or_else(|| cfg.home_dir.join("config.json"));
        cfg.config_file_path = json_path.clone();

        let has_json_file = json_path.is_file();
        if has_json_file {
            let raw = fs::read_to_string(&json_path)
                .with_context(|| format!("Failed reading config {}", json_path.display()))?;
            let mut parsed: Self = serde_json::from_str(&raw)
                .with_context(|| format!("Invalid JSON in {}", json_path.display()))?;
            parsed.config_file_path = json_path.clone();
            parsed.config_source = json_path.display().to_string();
            cfg = parsed;
        }

        let mut env_map: HashMap<String, (String, String)> = HashMap::new();
        merge_env_file_with_source(&cfg.home_dir.join(".env"), &mut env_map);
        merge_env_file_with_source(Path::new(".env"), &mut env_map);

        let resolve = |key: &str| -> Option<(String, String)> {
            if let Ok(v) = env::var(key) {
                if !v.trim().is_empty() {
                    return Some((v, format!("env:{key}")));
                }
            }
            env_map
                .get(key)
                .filter(|(v, _)| !v.trim().is_empty())
                .cloned()
        };

        if let Some((v, _)) = resolve("LIGHTBOT_WORKSPACE") {
            cfg.workspace_dir = PathBuf::from(v);
        }
        if let Some((v, _)) = resolve("LIGHTBOT_BIND") {
            cfg.bind_addr = v;
        }
        if let Some((v, src)) = resolve("OPENAI_BASE_URL") {
            cfg.openai_base_url = v;
            cfg.config_source = src;
        }
        if let Some((v, _)) = resolve("OPENAI_API_KEY") {
            cfg.openai_api_key = v;
        }
        if let Some((v, src)) = resolve("OPENAI_MODEL") {
            cfg.openai_model = v;
            if cfg.config_source == "defaults" {
                cfg.config_source = src;
            }
        }
        if let Some((v, _)) = resolve("LIGHTBOT_FALLBACK_MODELS") {
            cfg.fallback_models = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some((v, _)) = resolve("LIGHTBOT_PRIMARY_MODEL_VISION") {
            if let Ok(parsed) = parse_bool(&v) {
                cfg.primary_model_vision = parsed;
            }
        }
        if let Some((v, _)) = resolve("LIGHTBOT_VISION_MODEL") {
            cfg.vision_model = v.trim().to_string();
        }
        if let Some((v, _)) = resolve("LIGHTBOT_VISION_BASE_URL") {
            cfg.vision_base_url = v.trim().trim_end_matches('/').to_string();
        }
        if let Some((v, _)) = resolve("LIGHTBOT_VISION_API_KEY") {
            cfg.vision_api_key = v.trim().to_string();
        }
        if let Some((v, _)) = resolve("LIGHTBOT_VOICE_MODEL") {
            cfg.voice_model = v.trim().to_string();
        }
        if let Some((v, _)) = resolve("LIGHTBOT_VOICE_BASE_URL") {
            cfg.voice_base_url = v.trim().trim_end_matches('/').to_string();
        }
        if let Some((v, _)) = resolve("LIGHTBOT_VOICE_API_KEY") {
            cfg.voice_api_key = v.trim().to_string();
        }
        if let Some((v, _)) = resolve("LIGHTBOT_TOOLS_ENABLED") {
            if let Ok(parsed) = parse_bool(&v) {
                cfg.tools.enabled = parsed;
            }
        }
        if let Some((v, _)) = resolve("LIGHTBOT_TOOLS_WORKSPACE") {
            cfg.tools.workspace_root = v.trim().to_string();
        }
        for srv in &mut cfg.tools.mcp_servers {
            srv.normalize();
        }
        cfg.tools.permission_preset = cfg.tools.effective_permission_preset();
        cfg.tools.confirm_mutations = cfg.tools.permission_preset != "turbo";
        cfg.tools.max_steps = cfg.tools.max_steps.clamp(1, 20);

        if config_override.is_none() && !cfg.config_file_path.exists() {
            let _ = fs::create_dir_all(&cfg.workspace_dir);
            if cfg.save().is_ok() && cfg.config_source == "defaults" {
                cfg.config_source = cfg.config_file_path.display().to_string();
            }
        }

        Ok(cfg)
    }

    /// Persist config to `self.config_file_path` (0600 on Unix).
    pub fn save(&self) -> Result<PathBuf> {
        if let Some(parent) = self.config_file_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&self.config_file_path, format!("{json}\n"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.config_file_path, fs::Permissions::from_mode(0o600));
        }
        Ok(self.config_file_path.clone())
    }

    /// Set a known config key (`url`, `model`, `key`, `fallbacks`, `temperature`, `history-turns`, `system-prompt`, `bind`).
    pub fn set_field(&mut self, key: &str, value: &str) -> Result<&'static str> {
        match key.trim().to_lowercase().as_str() {
            "url" | "base-url" | "base_url" | "llm-url" | "openai_base_url" => {
                let normalized = value.trim().trim_end_matches('/').to_string();
                if normalized.is_empty() {
                    return Err(anyhow!("openai_base_url cannot be empty"));
                }
                self.openai_base_url = normalized;
                Ok("openai_base_url")
            }
            "model" | "llm-model" | "openai_model" => {
                let model = value.trim().to_string();
                if model.is_empty() {
                    return Err(anyhow!("openai_model cannot be empty"));
                }
                self.openai_model = model;
                Ok("openai_model")
            }
            "primary-vision" | "primary_model_vision" => {
                self.primary_model_vision = parse_bool(value)?;
                Ok("primary_model_vision")
            }
            "vision-model" | "vision_model" => {
                self.vision_model = value.trim().to_string();
                Ok("vision_model")
            }
            "vision-url" | "vision_base_url" => {
                self.vision_base_url = value.trim().trim_end_matches('/').to_string();
                Ok("vision_base_url")
            }
            "vision-key" | "vision_api_key" => {
                self.vision_api_key = value.trim().to_string();
                Ok("vision_api_key")
            }
            "voice-model" | "voice_model" => {
                self.voice_model = value.trim().to_string();
                Ok("voice_model")
            }
            "voice-url" | "voice_base_url" => {
                self.voice_base_url = value.trim().trim_end_matches('/').to_string();
                Ok("voice_base_url")
            }
            "voice-key" | "voice_api_key" => {
                self.voice_api_key = value.trim().to_string();
                Ok("voice_api_key")
            }
            "key" | "api-key" | "api_key" | "llm-key" | "openai_api_key" => {
                self.openai_api_key = value.trim().to_string();
                Ok("openai_api_key")
            }
            "fallbacks" | "fallback_models" => {
                self.fallback_models = value
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                Ok("fallback_models")
            }
            "temperature" | "temp" => {
                let temp = value
                    .trim()
                    .parse::<f32>()
                    .context("temperature must be a number like 0.2")?;
                if !(0.0..=2.0).contains(&temp) {
                    return Err(anyhow!("temperature must be between 0.0 and 2.0"));
                }
                self.temperature = temp;
                Ok("temperature")
            }
            "history-turns" | "history_turns" => {
                self.history_turns = value
                    .trim()
                    .parse::<usize>()
                    .context("history_turns must be a non-negative integer")?;
                Ok("history_turns")
            }
            "system-prompt" | "system_prompt" => {
                self.system_prompt = value.trim().to_string();
                Ok("system_prompt")
            }
            "bind" | "bind-addr" | "bind_addr" => {
                self.bind_addr = value.trim().to_string();
                Ok("bind_addr")
            }
            other => Err(anyhow!(
                "Unknown config key '{other}'. Valid keys: url, model, key, fallbacks, temperature, history-turns, system-prompt, bind, primary-vision, vision-model, vision-url, vision-key, voice-model, voice-url, voice-key"
            )),
        }
    }

    /// Apply a provider preset (`ollama`, `groq`, `openrouter`, `openai`).
    pub fn apply_preset(&mut self, preset: &str) -> Result<&'static str> {
        match preset.trim().to_lowercase().as_str() {
            "ollama" => {
                self.openai_base_url = "http://127.0.0.1:11434/v1".to_string();
                if self.openai_api_key.trim().is_empty() || self.openai_api_key == "ollama" {
                    self.openai_api_key = "ollama".to_string();
                }
                self.openai_model = "llama3.2".to_string();
                self.primary_model_vision = false;
                Ok("ollama (http://127.0.0.1:11434/v1)")
            }
            "groq" => {
                self.openai_base_url = "https://api.groq.com/openai/v1".to_string();
                self.openai_model = "openai/gpt-oss-120b".to_string();
                self.primary_model_vision = false;
                self.fallback_models = vec!["qwen/qwen3-32b".to_string()];
                Ok("groq (https://api.groq.com/openai/v1)")
            }
            "openrouter" => {
                self.openai_base_url = "https://openrouter.ai/api/v1".to_string();
                self.openai_model = "openrouter/free".to_string();
                self.primary_model_vision = false;
                Ok("openrouter (https://openrouter.ai/api/v1)")
            }
            "openai" => {
                self.openai_base_url = "https://api.openai.com/v1".to_string();
                self.openai_model = "gpt-4o-mini".to_string();
                self.primary_model_vision = true;
                Ok("openai (https://api.openai.com/v1)")
            }
            other => Err(anyhow!(
                "Unknown preset '{other}'. Valid presets: ollama, groq, openrouter, openai"
            )),
        }
    }

    /// Returns a masked version of the API key for safe display.
    pub fn masked_api_key(&self) -> String {
        mask_secret(&self.openai_api_key)
    }

    /// Returns a masked version of the optional vision API key.
    pub fn masked_vision_api_key(&self) -> String {
        mask_secret(&self.vision_api_key)
    }

    /// Returns a masked version of the optional voice API key.
    pub fn masked_voice_api_key(&self) -> String {
        mask_secret(&self.voice_api_key)
    }

    /// Resolve effective `(base_url, api_key)` for an optional override endpoint without leaking
    /// the primary API key to a different provider host.
    pub fn resolve_override_endpoint<'a>(
        &'a self,
        override_url: &'a str,
        override_key: &'a str,
    ) -> (&'a str, &'a str) {
        let base_override = override_url.trim().trim_end_matches('/');
        let target_url = if base_override.is_empty() {
            self.openai_base_url.trim().trim_end_matches('/')
        } else {
            base_override
        };
        let key_override = override_key.trim();
        let target_key = if !key_override.is_empty() {
            key_override
        } else if target_url == self.openai_base_url.trim().trim_end_matches('/') {
            self.openai_api_key.trim()
        } else {
            ""
        };
        (target_url, target_key)
    }

    /// Returns `(base_url, api_key)` used for dedicated vision model requests.
    pub fn effective_vision_endpoint(&self) -> (&str, &str) {
        self.resolve_override_endpoint(&self.vision_base_url, &self.vision_api_key)
    }

    /// Returns `(base_url, api_key)` used for voice transcription requests.
    pub fn effective_voice_endpoint(&self) -> (&str, &str) {
        self.resolve_override_endpoint(&self.voice_base_url, &self.voice_api_key)
    }

    /// Returns directory for persisted session JSONL files.
    pub fn sessions_dir(&self) -> PathBuf {
        self.home_dir.join("sessions")
    }

    /// Returns the effective root directory for built-in workspace & terminal tools.
    pub fn effective_workspace_root(&self) -> PathBuf {
        let custom = self.tools.workspace_root.trim();
        if custom.is_empty() {
            return self.workspace_dir.clone();
        }
        if let Some(rest) = custom.strip_prefix("~/") {
            if let Some(home) = dirs::home_dir() {
                return home.join(rest);
            }
        } else if custom == "~" {
            if let Some(home) = dirs::home_dir() {
                return home;
            }
        }
        PathBuf::from(custom)
    }
}

pub fn sanitize_slug(input: &str) -> String {
    let mut out = String::new();
    let mut last_sep = false;
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_sep = false;
        } else if !last_sep && !out.is_empty() {
            out.push('_');
            last_sep = true;
        }
    }
    out.trim_end_matches('_').to_string()
}

pub fn is_sensitive_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper.contains("KEY")
        || upper.contains("TOKEN")
        || upper.contains("SECRET")
        || upper.contains("PASSWORD")
        || upper.contains("AUTH")
        || upper.contains("CREDENTIAL")
}

/// Mask sensitive environment/header values while keeping ordinary keys editable.
pub fn mask_sensitive_map(map: &HashMap<String, String>) -> HashMap<String, String> {
    map.iter()
        .map(|(k, v)| {
            let out_v = if is_sensitive_key(k) {
                mask_secret(v)
            } else {
                v.clone()
            };
            (k.clone(), out_v)
        })
        .collect()
}

/// Merge updated env/header entries while preserving existing secret values when the incoming value
/// matches the masked representation (`head...tail` or `****`).
pub fn merge_sensitive_map(
    incoming: HashMap<String, String>,
    existing: Option<&HashMap<String, String>>,
) -> HashMap<String, String> {
    let mut out = HashMap::with_capacity(incoming.len());
    for (k, v) in incoming {
        let key = k.trim().to_string();
        if key.is_empty() {
            continue;
        }
        if is_sensitive_key(&key) {
            if let Some(prev) = existing.and_then(|m| m.get(&key)) {
                if v == mask_secret(prev) {
                    out.insert(key, prev.clone());
                    continue;
                }
            }
        }
        out.insert(key, v);
    }
    out
}

pub fn mask_secret(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return "(unset)".to_string();
    }
    if t == "ollama" {
        return "ollama".to_string();
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 8 {
        return "****".to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}...{tail}")
}

/// Parse `.env` key=value lines into `out` keeping only the raw values.
#[allow(dead_code)]
pub fn merge_env_file(path: &Path, out: &mut HashMap<String, String>) {
    let mut tracked = HashMap::new();
    merge_env_file_with_source(path, &mut tracked);
    for (k, (v, _)) in tracked {
        out.insert(k, v);
    }
}

fn merge_env_file_with_source(path: &Path, out: &mut HashMap<String, (String, String)>) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let src = path.display().to_string();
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
            out.insert(key.to_string(), (val, src.clone()));
        }
    }
}

fn parse_bool(raw: &str) -> Result<bool> {
    match raw.trim().to_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        other => Err(anyhow!("Expected boolean (true/false), got '{other}'")),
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
    fn saves_reloads_and_ignores_legacy_json_fields() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.json");
        fs::write(
            &cfg_path,
            r#"{
                "openai_base_url": "https://api.groq.com/openai/v1",
                "openai_api_key": "gsk_1234567890abcd",
                "openai_model": "openai/gpt-oss-120b",
                "max_turns": 8,
                "restrict_workspace": false,
                "gateways": { "telegram_bot_token": "old" }
            }"#,
        )
        .unwrap();

        let loaded = AppConfig::load(Some(&cfg_path)).unwrap();
        assert_eq!(loaded.openai_base_url, "https://api.groq.com/openai/v1");
        assert_eq!(loaded.openai_model, "openai/gpt-oss-120b");
        assert_eq!(loaded.masked_api_key(), "gsk_...abcd");
    }

    #[test]
    fn resolves_vision_and_voice_override_endpoints_safely() {
        let mut cfg = AppConfig {
            openai_base_url: "https://api.groq.com/openai/v1".to_string(),
            openai_api_key: "gsk_primary_secret".to_string(),
            ..Default::default()
        };

        // Inherit primary URL and key when overrides are empty
        assert_eq!(
            cfg.effective_vision_endpoint(),
            ("https://api.groq.com/openai/v1", "gsk_primary_secret")
        );

        // Custom URL without custom key must NOT leak primary key
        cfg.voice_base_url = "http://127.0.0.1:8000/v1".to_string();
        assert_eq!(
            cfg.effective_voice_endpoint(),
            ("http://127.0.0.1:8000/v1", "")
        );

        // Custom URL + custom key uses custom key
        cfg.voice_api_key = "custom-voice-key".to_string();
        assert_eq!(
            cfg.effective_voice_endpoint(),
            ("http://127.0.0.1:8000/v1", "custom-voice-key")
        );

        // set_field updates vision and voice keys cleanly
        assert_eq!(
            cfg.set_field("vision-model", "llama-3.2-vision").unwrap(),
            "vision_model"
        );
        assert_eq!(
            cfg.set_field("primary-vision", "true").unwrap(),
            "primary_model_vision"
        );
        assert!(cfg.primary_model_vision);
        assert_eq!(cfg.vision_model, "llama-3.2-vision");
    }

    #[test]
    fn masks_and_preserves_mcp_secrets_and_tool_toggles() {
        let mut prev_env = HashMap::new();
        prev_env.insert("GITHUB_TOKEN".to_string(), "ghp_supersecret1234".to_string());
        prev_env.insert("LOG_LEVEL".to_string(), "info".to_string());

        let masked = mask_sensitive_map(&prev_env);
        assert_eq!(masked.get("GITHUB_TOKEN").unwrap(), "ghp_...1234");
        assert_eq!(masked.get("LOG_LEVEL").unwrap(), "info");

        let mut incoming = HashMap::new();
        incoming.insert("GITHUB_TOKEN".to_string(), "ghp_...1234".to_string());
        incoming.insert("LOG_LEVEL".to_string(), "debug".to_string());
        let merged = merge_sensitive_map(incoming, Some(&prev_env));
        assert_eq!(merged.get("GITHUB_TOKEN").unwrap(), "ghp_supersecret1234");
        assert_eq!(merged.get("LOG_LEVEL").unwrap(), "debug");

        let mut srv = McpServerConfig {
            name: "GitHub Server".to_string(),
            url: "http://127.0.0.1:9000/mcp/".to_string(),
            ..Default::default()
        };
        srv.normalize();
        assert_eq!(srv.id, "github_server");
        assert_eq!(srv.transport, "http");
        assert_eq!(srv.url, "http://127.0.0.1:9000/mcp");
        assert!(srv.is_tool_enabled("list_issues"));
        srv.tool_enabled.insert("list_issues".to_string(), false);
        assert!(!srv.is_tool_enabled("list_issues"));
    }
}

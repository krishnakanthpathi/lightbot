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
    pub history_turns: usize,
    pub system_prompt: String,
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
            fallback_models: Vec::new(),
            temperature: 0.2,
            history_turns: 12,
            system_prompt: DEFAULT_SYSTEM_PROMPT.to_string(),
            config_source: "defaults".to_string(),
            config_file_path,
        }
    }
}

pub const DEFAULT_SYSTEM_PROMPT: &str = "\
You are LightBot, a minimal, clear AI assistant.\n\
Give short, direct answers in plain simple English unless asked for more detail.";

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
                "Unknown config key '{other}'. Valid keys: url, model, key, fallbacks, temperature, history-turns, system-prompt, bind"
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
                Ok("ollama (http://127.0.0.1:11434/v1)")
            }
            "groq" => {
                self.openai_base_url = "https://api.groq.com/openai/v1".to_string();
                self.openai_model = "openai/gpt-oss-120b".to_string();
                self.fallback_models = vec!["qwen/qwen3-32b".to_string()];
                Ok("groq (https://api.groq.com/openai/v1)")
            }
            "openrouter" => {
                self.openai_base_url = "https://openrouter.ai/api/v1".to_string();
                self.openai_model = "openrouter/free".to_string();
                Ok("openrouter (https://openrouter.ai/api/v1)")
            }
            "openai" => {
                self.openai_base_url = "https://api.openai.com/v1".to_string();
                self.openai_model = "gpt-4o-mini".to_string();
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

    /// Returns directory for persisted session JSONL files.
    pub fn sessions_dir(&self) -> PathBuf {
        self.home_dir.join("sessions")
    }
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
}

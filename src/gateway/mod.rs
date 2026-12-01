//! Gateway routing layer.
//!
//! - WhatsApp -> routed through connected `whatsapp-mcp` stdio server
//! - Discord  -> routed through connected `discord-bot-mcp` stdio server (REST/WS in Part 2)
//! - Telegram -> native Bot API HTTP polling & sending (`telegram.rs`)

pub mod telegram;

use crate::config::AppConfig;
use crate::mcp::McpManager;
use crate::gateway::telegram::TelegramGateway;
use anyhow::{anyhow, Result};
use serde::Serialize;
use serde_json::json;
use std::sync::Arc;

/// Status summary for each configured messaging gateway.
#[derive(Debug, Clone, Serialize)]
pub struct GatewayStatusReport {
    pub whatsapp_mcp_connected: bool,
    pub discord_mcp_connected: bool,
    pub telegram_configured: bool,
}

/// Unified gateway router dispatching outbound messages across WhatsApp, Discord, and Telegram.
#[derive(Clone)]
pub struct GatewayRouter {
    config: AppConfig,
    mcp: Arc<McpManager>,
    telegram: Option<TelegramGateway>,
}

impl GatewayRouter {
    pub fn new(config: AppConfig, mcp: Arc<McpManager>) -> Result<Self> {
        let tg = TelegramGateway::new(
            config.gateways.telegram_bot_token.clone(),
            config.gateways.telegram_allow_from.clone(),
        )?;
        let telegram = if tg.is_configured() { Some(tg) } else { None };
        Ok(Self {
            config,
            mcp,
            telegram,
        })
    }

    pub fn telegram(&self) -> Option<&TelegramGateway> {
        self.telegram.as_ref()
    }

    pub fn status(&self) -> GatewayStatusReport {
        GatewayStatusReport {
            whatsapp_mcp_connected: self
                .mcp
                .has_server(&self.config.gateways.whatsapp_mcp_server),
            discord_mcp_connected: self
                .mcp
                .has_server(&self.config.gateways.discord_mcp_server),
            telegram_configured: self.telegram.is_some(),
        }
    }

    /// Dispatch a message to `whatsapp`, `discord`, or `telegram`.
    pub async fn send(&self, channel: &str, target: &str, message: &str) -> Result<String> {
        match channel.to_lowercase().as_str() {
            "whatsapp" | "wa" => self.send_whatsapp_via_mcp(target, message).await,
            "discord" | "dc" => self.send_discord_via_mcp(target, message).await,
            "telegram" | "tg" => {
                let tg = self
                    .telegram
                    .as_ref()
                    .ok_or_else(|| anyhow!("Telegram gateway is not configured (missing TELEGRAM_BOT_TOKEN)"))?;
                tg.send_message(target, message).await?;
                Ok(format!("Sent Telegram message to {target}"))
            }
            other => Err(anyhow!(
                "Unsupported gateway channel '{other}'. Expected whatsapp, discord, or telegram."
            )),
        }
    }

    async fn send_whatsapp_via_mcp(&self, recipient: &str, message: &str) -> Result<String> {
        let server = &self.config.gateways.whatsapp_mcp_server;
        self.mcp
            .call_server_tool(
                server,
                "whatsapp_send_message",
                json!({
                    "recipient": recipient,
                    "message": message
                }),
            )
            .await
    }

    async fn send_discord_via_mcp(&self, target: &str, message: &str) -> Result<String> {
        let server = &self.config.gateways.discord_mcp_server;
        let mut results = Vec::new();

        if let Some(user_id) = target.strip_prefix("dm:") {
            for chunk in split_message(message, 1950) {
                let out = self
                    .mcp
                    .call_server_tool(
                        server,
                        "discord_send_direct_message",
                        json!({
                            "user_id": user_id,
                            "content": chunk
                        }),
                    )
                    .await?;
                results.push(out);
            }
        } else {
            for chunk in split_message(message, 1950) {
                let out = self
                    .mcp
                    .call_server_tool(
                        server,
                        "discord_send_message",
                        json!({
                            "channel_id": target,
                            "content": chunk
                        }),
                    )
                    .await?;
                results.push(out);
            }
        }
        Ok(results.join("\n"))
    }
}

/// Split long text cleanly along line/space boundaries inside `max_chars`.
pub fn split_message(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in text.split_inclusive('\n') {
        if current.chars().count() + line.chars().count() > max_chars && !current.is_empty() {
            chunks.push(current.trim_end().to_string());
            current.clear();
        }
        if line.chars().count() > max_chars {
            for ch in line.chars() {
                if current.chars().count() >= max_chars {
                    chunks.push(current.clone());
                    current.clear();
                }
                current.push(ch);
            }
        } else {
            current.push_str(line);
        }
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim_end().to_string());
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_long_messages_without_dropping_text() {
        let text = "line one\nline two\nline three\nline four";
        let parts = split_message(text, 18);
        assert!(parts.len() >= 2);
        for p in &parts {
            assert!(p.chars().count() <= 18);
        }
        let rejoined = parts.join("\n");
        assert!(rejoined.contains("line one"));
        assert!(rejoined.contains("line four"));
    }
}

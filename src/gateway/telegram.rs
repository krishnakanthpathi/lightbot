//! Telegram Bot API long-polling gateway (pure HTTP via reqwest).

use crate::agent::Agent;
use crate::gateway::split_message;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::sleep;
use tracing::{error, info, warn};

#[derive(Debug, Deserialize)]
struct TgUpdatesResponse {
    ok: bool,
    #[serde(default)]
    result: Vec<TgUpdate>,
}

#[derive(Debug, Deserialize)]
struct TgUpdate {
    update_id: i64,
    message: Option<TgMessage>,
}

#[derive(Debug, Deserialize)]
struct TgMessage {
    chat: TgChat,
    from: Option<TgUser>,
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TgChat {
    id: i64,
}

#[derive(Debug, Deserialize)]
struct TgUser {
    id: i64,
}

#[derive(Clone)]
pub struct TelegramGateway {
    http: Client,
    token: String,
    allow_from: Vec<String>,
}

impl TelegramGateway {
    pub fn new(token: String, allow_from: Vec<String>) -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(40))
            .build()
            .context("Failed building Telegram HTTP client")?;
        Ok(Self {
            http,
            token: token.trim().to_string(),
            allow_from,
        })
    }

    pub fn is_configured(&self) -> bool {
        !self.token.is_empty()
    }

    /// Send a text message to a Telegram chat ID, splitting safely at 4000 chars.
    pub async fn send_message(&self, chat_id: &str, text: &str) -> Result<()> {
        if !self.is_configured() {
            return Err(anyhow!("TELEGRAM_BOT_TOKEN is not configured"));
        }
        let url = format!("https://api.telegram.org/bot{}/sendMessage", self.token);
        for chunk in split_message(text, 4000) {
            let resp = self
                .http
                .post(&url)
                .json(&json!({
                    "chat_id": chat_id,
                    "text": chunk
                }))
                .send()
                .await?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(anyhow!("Telegram sendMessage HTTP {status}: {body}"));
            }
        }
        Ok(())
    }

    /// Long-polling loop forwarding allowed Telegram messages to `agent`.
    pub async fn run_polling_loop(self, agent: Arc<Agent>) {
        info!("Telegram polling gateway started");
        let mut offset: i64 = 0;
        let url = format!("https://api.telegram.org/bot{}/getUpdates", self.token);

        loop {
            let res = self
                .http
                .get(&url)
                .query(&[
                    ("offset", offset.to_string()),
                    ("timeout", "25".to_string()),
                ])
                .send()
                .await;

            match res {
                Ok(resp) => {
                    if !resp.status().is_success() {
                        warn!(status = %resp.status(), "Telegram getUpdates non-2xx");
                        sleep(Duration::from_secs(3)).await;
                        continue;
                    }
                    let Ok(parsed) = resp.json::<TgUpdatesResponse>().await else {
                        sleep(Duration::from_secs(2)).await;
                        continue;
                    };
                    if !parsed.ok {
                        sleep(Duration::from_secs(2)).await;
                        continue;
                    }
                    for upd in parsed.result {
                        offset = upd.update_id + 1;
                        let Some(msg) = upd.message else { continue };
                        let Some(text) = msg.text else { continue };
                        let chat_id = msg.chat.id.to_string();
                        let user_id = msg
                            .from
                            .map(|u| u.id.to_string())
                            .unwrap_or_else(|| chat_id.clone());

                        if !self.is_allowed(&user_id, &chat_id) {
                            warn!(user_id = %user_id, chat_id = %chat_id, "Ignored Telegram message from unauthorized user");
                            continue;
                        }

                        let session = format!("tg_{chat_id}");
                        let agent_ref = Arc::clone(&agent);
                        let gw = self.clone();
                        tokio::spawn(async move {
                            match agent_ref.run(&session, "telegram", &text).await {
                                Ok(reply) => {
                                    if let Err(e) = gw.send_message(&chat_id, &reply.output).await {
                                        error!(error = %e, "Failed replying on Telegram");
                                    }
                                }
                                Err(e) => {
                                    let _ = gw
                                        .send_message(&chat_id, &format!("Error: {e}"))
                                        .await;
                                }
                            }
                        });
                    }
                }
                Err(e) => {
                    warn!(error = %e, "Telegram polling network error");
                    sleep(Duration::from_secs(3)).await;
                }
            }
        }
    }

    fn is_allowed(&self, user_id: &str, chat_id: &str) -> bool {
        if self.allow_from.is_empty() || self.allow_from.iter().any(|x| x == "*") {
            return true;
        }
        self.allow_from.iter().any(|x| x == user_id || x == chat_id)
    }
}

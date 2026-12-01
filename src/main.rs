//! LightBot CLI entry point.

mod agent;
mod brand;
mod config;
mod gateway;
mod llm;
mod mcp;
mod server;
mod skills;
mod tools;

use crate::agent::Agent;
use crate::config::AppConfig;
use crate::gateway::GatewayRouter;
use crate::llm::LlmClient;
use crate::mcp::McpManager;
use crate::skills::SkillRegistry;
use crate::tools::ToolRegistry;
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "lightbot", version, about = "LightBot: minimal, small, accurate Rust AI agent with MCP gateways")]
struct Cli {
    /// Optional path to config.json
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Disable connecting to stdio MCP servers for faster dry runs
    #[arg(long, global = true)]
    no_mcp: bool,

    /// Disable ANSI color in CLI banner output
    #[arg(long, global = true)]
    no_color: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Show LightBot mascot banner and version info
    Version,
    /// Run a single prompt and print the response
    Run {
        prompt: String,
        #[arg(short, long, default_value = "cli:default")]
        session: String,
        /// Optional outbound dispatch formatted as channel:target (e.g. whatsapp:dad or discord:12345)
        #[arg(long)]
        send: Option<String>,
    },
    /// Interactive terminal chat REPL
    Chat {
        #[arg(short, long, default_value = "cli:repl")]
        session: String,
    },
    /// Start HTTP test server and configured polling gateways
    Serve {
        #[arg(long)]
        bind: Option<String>,
    },
    /// List loaded native and MCP tools
    Tools,
    /// List loaded markdown skills
    Skills,
    /// Inspect or test messaging gateways
    Gateway {
        #[command(subcommand)]
        action: GatewayCmd,
    },
}

#[derive(Subcommand)]
enum GatewayCmd {
    /// Show connection status for WhatsApp MCP, Discord MCP, and Telegram
    Status,
    /// Send a test message through a configured gateway
    Send {
        #[arg(long)]
        channel: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        text: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("lightbot=info")),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();
    let use_color = brand::should_use_color(cli.no_color);

    let Some(command) = cli.command else {
        println!("{}", brand::render_banner(use_color, None));
        println!("\nCommands: chat | run \"<prompt>\" | serve | tools | skills | gateway status | version | --help");
        return Ok(());
    };

    if matches!(command, Commands::Version) {
        println!("{}", brand::render_banner(use_color, None));
        return Ok(());
    }

    let cfg = AppConfig::load(cli.config.as_deref())?;

    let mcp_configs = if cli.no_mcp {
        Default::default()
    } else {
        cfg.load_mcp_servers()?
    };
    let mcp = Arc::new(McpManager::connect_all(&mcp_configs).await);
    let tools = Arc::new(ToolRegistry::new(cfg.clone(), Arc::clone(&mcp))?);
    let skills = SkillRegistry::load(&cfg.workspace_dir, &cfg.skill_dirs());
    let llm = LlmClient::new(
        cfg.openai_base_url.clone(),
        cfg.openai_api_key.clone(),
        cfg.openai_model.clone(),
        cfg.fallback_models.clone(),
        cfg.temperature,
    )?;
    let agent = Arc::new(Agent::new(cfg.clone(), llm, skills, Arc::clone(&tools)));
    let gateways = Arc::new(GatewayRouter::new(cfg.clone(), Arc::clone(&mcp))?);

    match command {
        Commands::Version => unreachable!("handled before config load"),
        Commands::Run {
            prompt,
            session,
            send,
        } => {
            let reply = agent.run(&session, "cli", &prompt).await?;
            println!("{}", reply.output);
            if let Some(target_spec) = send {
                let Some((chan, dest)) = target_spec.split_once(':') else {
                    anyhow::bail!("--send must be formatted as channel:target");
                };
                let res = gateways.send(chan, dest, &reply.output).await?;
                eprintln!("[gateway:{chan}] {res}");
            }
        }
        Commands::Chat { session } => {
            let summary = format!(
                "model: {} · tools: {} · skills: {}",
                cfg.openai_model,
                tools.all_definitions().len(),
                agent.skills().list().len()
            );
            println!("{}\n", brand::render_banner(use_color, Some(&summary)));
            println!("Type /exit to quit, /reset to clear.");
            let stdin = io::stdin();
            let mut stdout = io::stdout();
            for line in stdin.lock().lines() {
                print!("> ");
                let _ = stdout.flush();
                let Ok(input) = line else { break };
                let trimmed = input.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed == "/exit" || trimmed == "/quit" {
                    break;
                }
                match agent.run(&session, "cli", trimmed).await {
                    Ok(reply) => println!("\n{}\n", reply.output),
                    Err(e) => eprintln!("\nError: {e}\n"),
                }
            }
        }
        Commands::Serve { bind } => {
            if let Some(tg) = gateways.telegram().cloned() {
                let agent_tg = Arc::clone(&agent);
                tokio::spawn(async move {
                    tg.run_polling_loop(agent_tg).await;
                });
            }
            let addr = bind.unwrap_or_else(|| cfg.bind_addr.clone());
            server::serve(agent, gateways, &addr).await?;
        }
        Commands::Tools => {
            println!("Connected MCP servers: {:?}", mcp.connected_servers());
            if !mcp.failed_servers().is_empty() {
                println!("Failed MCP servers: {:?}", mcp.failed_servers());
            }
            for t in tools.all_definitions() {
                println!("- {}: {}", t.function.name, t.function.description);
            }
        }
        Commands::Skills => {
            for s in agent.skills().list() {
                println!(
                    "- {} ({}) triggers={:?}",
                    s.name, s.description, s.triggers
                );
            }
        }
        Commands::Gateway { action } => match action {
            GatewayCmd::Status => {
                println!("{}", serde_json::to_string_pretty(&gateways.status())?);
            }
            GatewayCmd::Send { channel, to, text } => {
                let out = gateways.send(&channel, &to, &text).await?;
                println!("{out}");
            }
        },
    }

    Ok(())
}

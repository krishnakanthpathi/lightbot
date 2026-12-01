# LightBot

![LightBot Mascot](assets/lightbot-mascot.png)

Minimal, small, accurate Rust AI agent built as a leaner replacement for Python `maxi` and Go `picoclaw`.

## Build & Test

```bash
cargo test
cargo build --release
```

## Quick Commands

```bash
# Show EVE-inspired mascot banner & active config summary
lightbot

# View or update configuration (url, model, key, presets)
lightbot config
lightbot config preset groq       # or: ollama | openrouter
lightbot config set key YOUR_KEY

# List loaded native + MCP tools (reads ~/.maxi/mcp_config.json automatically if present)
lightbot tools

# List loaded skills
lightbot skills

# Check gateway readiness
lightbot gateway status

# Run one prompt (fast dry test without MCP)
lightbot --no-mcp run "List files in the workspace"

# Interactive TUI (default on interactive terminal; use --plain for inline streaming REPL)
lightbot chat
lightbot tui
lightbot chat --plain

# Start local HTTP API + Telegram polling (if TELEGRAM_BOT_TOKEN is set)
lightbot serve
```

## Parts Roadmap

1. **Part 1 (Done):** Rust core engine (`config`, `skills`, `llm` fallback, strict schema validation, native tools + `lmem`, stdio MCP client, CLI/REPL, HTTP test server, WhatsApp/Discord MCP outbound router, Telegram polling).
2. **Part 2:** Real-time Discord Gateway WebSocket (`MESSAGE_CREATE`) + inbound WhatsApp event queue/poll tool in `whatsapp-mcp`.
3. **Part 3:** Background cron scheduler + `/pico/ws` (`18790` voice bridge) + `/ws` streaming.
4. **Part 4:** Static `armv7-unknown-linux-musleabihf` cross-compile (`cargo-zigbuild`) and optional deploy to `ssh rk`.

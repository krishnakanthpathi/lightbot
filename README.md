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
# Show EVE-inspired mascot banner & version
./target/release/lightbot version

# List loaded native + MCP tools (reads ~/.maxi/mcp_config.json automatically if present)
./target/release/lightbot tools

# List loaded skills
./target/release/lightbot skills

# Check gateway readiness
./target/release/lightbot gateway status

# Run one prompt (fast dry test without MCP)
./target/release/lightbot --no-mcp run "List files in the workspace"

# Interactive REPL
./target/release/lightbot chat

# Start local HTTP API + Telegram polling (if TELEGRAM_BOT_TOKEN is set)
./target/release/lightbot serve
```

## Parts Roadmap

1. **Part 1 (Done):** Rust core engine (`config`, `skills`, `llm` fallback, strict schema validation, native tools + `lmem`, stdio MCP client, CLI/REPL, HTTP test server, WhatsApp/Discord MCP outbound router, Telegram polling).
2. **Part 2:** Real-time Discord Gateway WebSocket (`MESSAGE_CREATE`) + inbound WhatsApp event queue/poll tool in `whatsapp-mcp`.
3. **Part 3:** Background cron scheduler + `/pico/ws` (`18790` voice bridge) + `/ws` streaming.
4. **Part 4:** Static `armv7-unknown-linux-musleabihf` cross-compile (`cargo-zigbuild`) and optional deploy to `ssh rk`.

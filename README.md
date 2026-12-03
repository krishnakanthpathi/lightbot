# LightBot

![LightBot Mascot](assets/lightbot-mascot.png)

Minimal Rust chat agent backend with a Vercel AI SDK-compatible streaming API and a React + `@ai-sdk/react` web frontend.

## Build & Test

```bash
# Backend tests
cargo test

# Frontend type-check & production build
cd web && pnpm run build
```

## Run Locally

Start the Rust backend (`127.0.0.1:4849` by default):

```bash
cargo run -- serve
```

In a second terminal, start the React frontend (`http://127.0.0.1:5173`):

```bash
cd web && pnpm dev
```

## HTTP Endpoints

- `POST /api/chat` — Vercel AI SDK UI message stream (`x-vercel-ai-ui-message-stream: v1`) emitting `reasoning-*` and `text-*` chunks, with multimodal image routing to `vision_model` or vision-enabled primary models.
- `POST /api/audio/transcriptions` — Multipart audio transcription forwarded to `{voice_base_url}/audio/transcriptions` using `voice_model`.
- `GET /api/config` / `PUT /api/config` — Read and update active provider URL, model, API key, vision/voice settings, fallback models, temperature, history turns, and system prompt.
- `POST /api/config/preset` — Apply a provider preset (`ollama`, `groq`, `openrouter`, `openai`).
- `GET /api/models` / `POST /api/models` — Query `{openai_base_url}/models` and provider capability metadata.
- `GET /api/health` — Backend status summary.

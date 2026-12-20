# Switchboard (`switchboardd`)

Advisory model router daemon in Rust with sticky-with-escalation routing, calibrated Laya classification (HTTP sidecar or in-process ONNX/Candle), SQLite WAL audit logging, and a replay evaluation CLI (`swb`).

> **Advisory-only**: Switchboard recommends `(provider, model, tier, effort)` over a local HTTP/Unix socket API. It does not perform TLS MITM proxying, binary patching, or OAuth token harvesting. `shadow_mode` defaults to `true`.

## Workspace Layout

- `crates/switchboard-core`: Pure routing state machine (`Router`), `Tier`/`Effort`/`TurnKind` types, `Classifier` and `ProviderPolicy` traits. Zero HTTP or vendor dependencies.
- `crates/switchboard-laya`: `PreRouterStripper`, `HttpLayaClient`, `OnnxLayaClient` (`--features local-onnx`), and `CandleLayaClient` (`--features local-candle`) with temperature scaling `softmax(logits / T)` and confidence/margin abstention. (`MockClassifier` is gated behind `test-utils`.)
- `crates/switchboard-store`: SQLite WAL persistence (`sessions` and `route_decisions` tables, SHA-256 `prompt_hash`, schema migrations).
- `crates/switchboard-providers`: `GeminiPolicy`, `CodexPolicy`, `ClaudePolicy`, and `ProviderRegistry` with configurable `fallback_provider`.
- `crates/switchboardd`: Axum daemon exposing `GET /health`, `POST /v1/route`, and `POST /v1/pin` on `127.0.0.1:4720` or Unix domain socket.
- `crates/switchboard-cli`: `swb` CLI (`init`, `doctor`, `route-check`, `tail`, `eval`, `hook`, `pin`, `unpin`, `stats`).
- `plugins/`: Thin fail-open advisory shims for POSIX shell (`swb-preturn.sh`), TypeScript (`t3code-shim/switchboard.ts`), and Rust (`cloudroom-shim/lib_snippet.rs`).

## Quick Start

Build and run tests:

```bash
cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Initialize `~/.switchboard/` (config, `0600` bearer token, WAL SQLite DB) and run diagnostics:

```bash
cargo install --path crates/switchboard-cli
swb init
swb doctor
```

Start the daemon (HTTP Laya sidecar mode, or in-process ONNX with `--features local-onnx`):

```bash
SWITCHBOARD_TOKEN=$(cat ~/.switchboard/token) cargo run -p switchboardd --features local-onnx
```

Send a routing check via `swb`:

```bash
SWITCHBOARD_TOKEN=$(cat ~/.switchboard/token) swb route-check \
  --session-id s1 \
  --provider gemini \
  --turn-kind user-turn \
  --task "Refactor retry loop"
```

Inspect audit logs and stats:

```bash
swb tail --limit 20
swb stats --since 24h
```

Run the replay evaluation harness (ONNX or HTTP):

```bash
cargo run -p switchboard-cli --features local-onnx -- eval \
  --laya-mode onnx \
  --model-path ~/.switchboard/models/laya/model.onnx \
  --tokenizer-path ~/.switchboard/models/laya/tokenizer.json \
  --input evals/evals.jsonl \
  --out reports/report.json
```

## Configuration (`switchboard.toml`)

`switchboardd` loads configuration from `--config <path>`, `~/.switchboard/config.toml`, or `./switchboard.toml` (falling back to defaults):

```toml
shadow_mode = true
bind = "127.0.0.1:4720"

[laya]
mode = "http" # "http" | "onnx" | "candle"
url = "http://127.0.0.1:8088"
# model_path = "/Users/you/.switchboard/models/laya/model.onnx"
# tokenizer_path = "/Users/you/.switchboard/models/laya/tokenizer.json"
use_metal = false
timeout_ms = 250
temperature = 1.0
min_confidence = 0.60
min_margin = 0.15
# bearer_token_env = "SWITCHBOARD_LAYA_TOKEN"

[providers.gemini]
fast_model = "gemini-2.5-flash-lite"
balanced_model = "gemini-2.5-flash"
deep_model = "gemini-2.5-pro"

[providers.codex]
fast_model = "gpt-5-mini"
balanced_model = "gpt-5-codex"
deep_model = "gpt-5.3-codex"
# fallback_provider = "gemini"

[providers.claude]
fast_model = "claude-haiku-4-5"
balanced_model = "claude-sonnet-4-5"
deep_model = "claude-opus-4-5"
```

## API

- `GET /health` — Unauthenticated health check returning `{"status":"ok","shadow_mode":true}`.
- `POST /v1/route` — Requires `Authorization: Bearer <token>`.
- `POST /v1/pin` — Requires `Authorization: Bearer <token>`. Pins or unpins a session's explicit model.

Example `/v1/route` request:

```json
{
  "session_id": "s1",
  "provider": "gemini",
  "turn_kind": "user_turn",
  "task_text": "Refactor retry loop",
  "user_pin": null,
  "retry_count": 0,
  "provider_unavailable": false
}
```

Example `/v1/route` response:

```json
{
  "provider": "gemini",
  "model": "gemini-2.5-pro",
  "tier": "deep",
  "effort": "high",
  "confidence": 0.84,
  "abstained": false,
  "escalated": false,
  "shadow_mode": true,
  "reason": "laya_classified"
}
```

## Documentation

- [Architecture](docs/architecture.md) — Crate responsibilities, routing state machine, Laya calibration/ONNX/Candle backends, and SQLite WAL schema.
- [Configuration](docs/configuration.md) — `switchboard.toml` schema, resolution order, CLI flags, and environment variables.
- [API & CLI Reference](docs/api-and-cli.md) — HTTP/UDS endpoints and `swb` (`init`, `doctor`, `route-check`, `tail`, `eval`, `hook`, `pin`, `unpin`, `stats`) usage.
- [Rollout & Rollback](docs/rollout.md) — Checklist for promoting from `shadow_mode = true` to `false` and immediate rollback.

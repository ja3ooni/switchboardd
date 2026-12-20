# Switchboard (`switchboardd`)

Advisory model router daemon in Rust with sticky-with-escalation routing, calibrated Laya classification, SQLite WAL audit logging, and a replay evaluation CLI (`swb`).

> **Advisory-only**: Switchboard recommends `(model, tier, effort)` over a local HTTP/Unix socket API. It does not perform TLS MITM proxying, binary patching, or OAuth token harvesting. `shadow_mode` defaults to `true`.

## Workspace Layout

- `crates/switchboard-core`: Pure routing state machine (`Router`), `Tier`/`Effort`/`TurnKind` types, `Classifier` and `ProviderPolicy` traits. Zero HTTP or vendor dependencies.
- `crates/switchboard-laya`: `PreRouterStripper`, `HttpLayaClient` (with temperature scaling `softmax(logits / T)` and confidence/margin abstention), and `MockClassifier`.
- `crates/switchboard-store`: SQLite WAL persistence (`sessions` and `route_decisions` tables, SHA-256 `prompt_hash`).
- `crates/switchboard-providers`: `GeminiPolicy` (TOML/env configurable) and Phase 2/3 stubs (`CodexPolicy`, `ClaudePolicy`).
- `crates/switchboardd`: Axum daemon exposing `GET /health` and bearer-authenticated `POST /v1/route` on `127.0.0.1:4720` or Unix domain socket.
- `crates/switchboard-cli`: `swb` CLI (`route-check`, `tail`, `eval`).

## Quick Start

Build and run tests:

```bash
cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Start the daemon (defaults to `127.0.0.1:4720`, `shadow_mode = true`, and `mock` classifier):

```bash
SWITCHBOARD_TOKEN=switchboard-dev-token cargo run -p switchboardd
```

Send a routing check via `swb`:

```bash
cargo run -p switchboard-cli -- route-check \
  --session-id s1 \
  --provider gemini \
  --turn-kind user-turn \
  --task "Refactor retry loop"
```

Inspect recent audit log entries:

```bash
cargo run -p switchboard-cli -- tail --limit 20
```

Run the replay evaluation harness:

```bash
cargo run -p switchboard-cli -- eval --input eval.jsonl --out report.json
```

## Configuration (`switchboard.toml`)

`switchboardd` loads configuration from `--config <path>`, `~/.switchboard/config.toml`, or `./switchboard.toml` (falling back to defaults):

```toml
shadow_mode = true
bind = "127.0.0.1:4720"

[laya]
mode = "mock" # "mock" | "http"
url = "http://127.0.0.1:8088"
timeout_ms = 250
temperature = 1.0
min_confidence = 0.60
min_margin = 0.15
# bearer_token_env = "SWITCHBOARD_LAYA_TOKEN"

[providers.gemini]
fast_model = "gemini-2.5-flash-lite"
balanced_model = "gemini-2.5-flash"
deep_model = "gemini-2.5-pro"
```

## API

- `GET /health` — Unauthenticated health check returning `{"status":"ok","shadow_mode":true}`.
- `POST /v1/route` — Requires `Authorization: Bearer <token>`.

Example request:

```json
{
  "session_id": "s1",
  "provider": "gemini",
  "turn_kind": "user_turn",
  "task_text": "Refactor retry loop",
  "user_pin": null,
  "retry_count": 0
}
```

Example response:

```json
{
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

- [Architecture](docs/architecture.md) — Crate responsibilities, routing state machine, Laya calibration, and SQLite WAL schema.
- [Configuration](docs/configuration.md) — `switchboard.toml` schema, resolution order, CLI flags, and environment variables.
- [API & CLI Reference](docs/api-and-cli.md) — HTTP/UDS endpoints and `swb` (`route-check`, `tail`, `eval`) usage.

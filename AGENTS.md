# Switchboard (Rust Advisory Model Router)

## Architecture Rules
- Single Cargo workspace with decoupled crates:
  - `crates/switchboard-core`: Pure routing logic, traits, sticky-with-escalation state machine. Zero HTTP, UI, or vendor-specific dependencies.
  - `crates/switchboard-laya`: `Classifier` implementations (`HttpLayaClient`, `OnnxLayaClient` behind `local-onnx`, `CandleLayaClient` behind `local-candle`, and `MockClassifier` gated behind `test-utils`) with `PreRouterStripper`, temperature scaling, and confidence/margin abstention.
  - `crates/switchboard-store`: Append-only SQLite WAL audit log + sticky session table (`rusqlite` with bundled feature, incremental migrations).
  - `crates/switchboard-providers`: `ProviderPolicy` mappers (`GeminiPolicy`, `CodexPolicy`, `ClaudePolicy`) and `ProviderRegistry` with configurable `fallback_provider`.
  - `crates/switchboardd`: Local advisory daemon over Unix socket (`~/.switchboard/switchboard.sock`) or `127.0.0.1:4720` with bearer token auth (`GET /health`, `POST /v1/route`, `POST /v1/pin`).
  - `crates/switchboard-cli`: CLI binary `swb` (`init`, `doctor`, `route-check`, `tail`, `eval`, `hook`, `pin`, `unpin`, `stats`).

## Hard Constraints
- Enforce `#![forbid(unsafe_code)]` across all crates.
- Advisory-only design: NEVER implement TLS MITM proxying, binary patching, or consumer OAuth token harvesting/replaying.
- Prompt-cache protection: NEVER invoke Laya on `tool_continuation` turns. Only classify `user_turn` and `error_retry` (when no user/session pin is set).
- Sticky-with-escalation: Only escalate upward (`Fast -> Balanced -> Deep`) within an active session unless the user explicitly overrides.
- Keep every `.rs` file focused and under 350 lines.

## Verification Loop
After any code change, run:
`cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`

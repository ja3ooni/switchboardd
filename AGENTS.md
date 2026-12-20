# Switchboard (Rust Advisory Model Router)

## Architecture Rules
- Single Cargo workspace with decoupled crates:
  - `crates/switchboard-core`: Pure routing logic, traits, sticky-with-escalation state machine. Zero HTTP, UI, or vendor-specific dependencies.
  - `crates/switchboard-laya`: `Classifier` implementation (HTTP sidecar client first, local ONNX/candle later) with temperature scaling and confidence/margin abstention.
  - `crates/switchboard-store`: Append-only SQLite audit log + sticky session table (`rusqlite` with bundled feature).
  - `crates/switchboard-providers`: `ProviderPolicy` mappers (`gemini` first; `codex` and `claude` as stubs/traits until Phase 2/3).
  - `crates/switchboardd`: Local advisory daemon over Unix socket (`~/.switchboard/switchboard.sock`) or `127.0.0.1:4720` with bearer token auth.
  - `crates/switchboard-cli`: CLI binary `swb` (`init`, `doctor`, `route-check`, `tail`, `eval`).

## Hard Constraints
- Enforce `#![forbid(unsafe_code)]` across all crates.
- Advisory-only design: NEVER implement TLS MITM proxying, binary patching, or consumer OAuth token harvesting/replaying.
- Prompt-cache protection: NEVER invoke Laya on `tool_continuation` turns. Only classify `user_turn` and `error_retry` (or when no user pin is set).
- Sticky-with-escalation: Only escalate upward (`Fast -> Balanced -> Deep`) within an active session unless the user explicitly overrides.
- Keep every `.rs` file focused and under 350 lines.

## Verification Loop
After any code change, run:
`cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`

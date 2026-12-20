# Switchboard Architecture

Switchboard is a local, advisory-only model router written in Rust. It recommends `(model, tier, effort)` for each turn without performing TLS MITM proxying, binary patching, or OAuth token harvesting.

## Workspace Crates

| Crate | Responsibility |
| --- | --- |
| `switchboard-core` | Pure routing state machine (`Router`), `Tier`/`Effort`/`TurnKind` types, `Classifier` and `ProviderPolicy` traits. Zero HTTP, UI, or vendor dependencies. |
| `switchboard-laya` | `PreRouterStripper`, `HttpLayaClient` (with temperature scaling and confidence/margin abstention), and deterministic `MockClassifier`. |
| `switchboard-store` | Thread-safe SQLite WAL persistence (`sessions` and `route_decisions` tables, SHA-256 `prompt_hash`). |
| `switchboard-providers` | `GeminiPolicy` (TOML/env configurable) and Phase 2/3 stubs (`CodexPolicy`, `ClaudePolicy`). |
| `switchboardd` | Axum HTTP / Unix domain socket daemon (`GET /health`, bearer-authenticated `POST /v1/route`). |
| `switchboard-cli` | `swb` CLI (`route-check`, `tail`, `eval`). |

All crates enforce `#![forbid(unsafe_code)]`.

## Routing State Machine (`switchboard-core`)

`Router::route(&req, sticky)` evaluates turns in strict priority order:

1. **User Pin Override (`req.user_pin`)**:
   - Returns immediately without invoking `Classifier`.
   - Sets `tier = pinned`, `effort = pinned.default_effort()`, `laya_invoked = false`, `reason = "user_pin"`.
2. **Prompt-Cache Protection (`TurnKind::ToolContinuation`)**:
   - Never invokes `Classifier` (`laya_invoked = false`).
   - Reuses `sticky.sticky_tier` and `sticky.sticky_effort` (`reason = "tool_continuation_sticky"`), or falls back to `Balanced`/`Medium` if no session exists (`reason = "tool_continuation_default"`).
3. **Classification (`TurnKind::UserTurn` / `TurnKind::ErrorRetry`)**:
   - Calls `Classifier::classify(&req.task_text)`.
   - **Abstention fallback**: If `output.abstained` is `true` or `output.confidence < confidence_threshold`, the candidate becomes `Tier::Balanced` / `Effort::Medium` (`abstained = true`, `reason = "abstention_fallback"`).
4. **Sticky-with-Escalation**:
   - Tiers are ordered `Fast < Balanced < Deep`.
   - On `UserTurn` with existing `sticky`: never downgrades below `sticky.sticky_tier` (`sticky_upward_escalation` if higher, `sticky_maintained` otherwise).
   - On `ErrorRetry` with existing `sticky`: escalates at least one tier upward (`Fast -> Balanced`, `Balanced -> Deep`, `Deep -> Deep`) and sets `escalated = true`, `reason = "error_retry_escalation"` when the tier increases.
   - On `ErrorRetry` without `sticky` and `retry_count > 0`: escalates the candidate tier one step upward.

## Laya Calibration (`switchboard-laya`)

1. **`PreRouterStripper`**:
   - Strips `diff --git` / unified diff blocks exceeding `max_diff_lines` (default `12`) with `[diff_stripped]`.
   - Strips fenced `json` tool schema blocks exceeding `max_schema_chars` (default `300`) with `[tool_schema_stripped]`.
   - Caps total length to `max_chars` (default `2000`).
2. **Temperature Scaling & Margin Abstention (`HttpLayaClient`)**:
   - Sends `{"task_text": stripped}` to `POST {url}/v1/classify` with a configurable timeout (default `250ms`) and optional env-backed bearer token (`bearer_token_env`).
   - Applies `softmax(logits / T)` to tier `logits` (and optional `effort_logits`).
   - Abstains (`abstained = true`) if `top1 < min_confidence` (default `0.60`) or `(top1 - top2) < min_margin` (default `0.15`).
   - **Graceful fallback**: On timeout, non-2xx HTTP status, or malformed JSON, returns `Tier::Balanced`, `Effort::Medium`, `confidence: 0.0`, `abstained: true` so `switchboardd` remains available.

## SQLite WAL Schema (`switchboard-store`)

`Store` initializes SQLite with `PRAGMA journal_mode = WAL;` and `PRAGMA foreign_keys = ON;`:

- **`sessions`**: `session_id` (PK), `provider`, `sticky_tier`, `sticky_effort`, `updated_at_ms`.
- **`route_decisions`**: `id` (PK), `session_id`, `provider`, `turn_kind`, `prompt_hash` (SHA-256 hex of `task_text`), `laya_tier`, `laya_confidence`, `abstained`, `chosen_tier`, `chosen_effort`, `chosen_model`, `escalated`, `shadow_mode`, `latency_ms`, `outcome_ok`, `reason`, `created_at_ms`.

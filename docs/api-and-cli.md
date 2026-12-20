# HTTP API & `swb` CLI Reference

## `switchboardd` HTTP / Unix Socket API

### `GET /health`
Unauthenticated health check.

Response (`200 OK`):
```json
{
  "status": "ok",
  "shadow_mode": true
}
```

### `POST /v1/route`
Requires `Authorization: Bearer <token>` header (`401 Unauthorized` if missing or invalid).

Request body:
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
- `turn_kind`: `"user_turn"` | `"tool_continuation"` | `"error_retry"`
- `user_pin`: `null` | `"fast"` | `"balanced"` | `"deep"`
- `provider`: `"gemini"` | `"codex"` | `"claude"` (unknown providers return `400 Bad Request`)
- `provider_unavailable`: when `true`, resolves via the provider's configured `fallback_provider` (or returns `503 Service Unavailable` if none is configured)

Response (`200 OK`):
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

### `POST /v1/pin`
Requires `Authorization: Bearer <token>` header. Pins or unpins an explicit model for a session.

Request body (set `model: null` to unpin):
```json
{
  "session_id": "s1",
  "model": "gpt-5.3-codex",
  "effort": "high"
}
```

Response (`200 OK`):
```json
{
  "session_id": "s1",
  "pinned_model": "gpt-5.3-codex"
}
```

---

## `swb` CLI (`switchboard-cli`)

### `swb init`
Initializes `~/.switchboard/` (`0700`), a random bearer token (`0600`), default `config.toml` (`shadow_mode = true`, `laya.mode = "http"`), and the SQLite database. Will not overwrite existing files unless `--force` is passed.

```bash
swb init [--dir ~/.switchboard] [--force]
```

### `swb doctor`
Runs diagnostics for `config.toml` parsing, bearer token permissions, SQLite WAL + schema version, provider model maps, `switchboardd` health, and Laya endpoint reachability (when `laya.mode = "http"`). Exits non-zero only on critical failures.

```bash
swb doctor [--dir ~/.switchboard] [--url http://127.0.0.1:4720]
```

### `swb route-check`
Sends a `POST /v1/route` request to a running `switchboardd` instance and prints the JSON response.

```bash
swb route-check \
  --url http://127.0.0.1:4720 \
  --token switchboard-dev-token \
  --session-id s1 \
  --provider gemini \
  --turn-kind user-turn \
  --task "Refactor retry loop" \
  --retry-count 0
```
Optional `--pin fast|balanced|deep` overrides classification.

### `swb hook`
Pre-turn advisory hook for shell, Cloudroom, or T3 Code shims. Reads `task_text` from `--text` or `stdin`, sends `POST /v1/route` over `--socket` or `--url`, and prints single-line JSON. Fails open with `{"model":null,"abstained":true,"reason":"daemon_unreachable"}` and exit `0` if `switchboardd` is unreachable.

```bash
echo "Fix typo" | swb hook --provider codex --session s1 --turn-kind user_turn
```

### `swb pin` & `swb unpin`
Sets or clears `pinned_by_user` directly in the SQLite `sessions` table.

```bash
swb pin --session s1 --model gpt-5.3-codex --effort high
swb unpin --session s1
```

### `swb tail`
Reads recent entries from the `route_decisions` SQLite table.

```bash
swb tail --db ~/.switchboard/switchboard.db --limit 20
swb tail --limit 10 --json
```

### `swb stats`
Queries `route_decisions` over a relative window (`m`, `h`, or `d`) and prints total turns, abstention rate, escalation rate, fallback rate, tier distribution, and p50/p95 latency.

```bash
swb stats --since 24h
```

### `swb eval`
Replays a JSONL dataset across `static_balanced`, `raw_laya`, and `calibrated_sticky` and prints a Markdown comparison table. Supports `--laya-mode http|onnx|candle`.

```bash
swb eval --laya-mode onnx \
  --model-path ~/.switchboard/models/laya/model.onnx \
  --tokenizer-path ~/.switchboard/models/laya/tokenizer.json \
  --input evals/evals.jsonl \
  --out reports/report.json
```

Input JSONL format (single-line JSONL or pretty-printed JSON objects):
```json
{"id":"1","task_text":"fix typo","expected_tier":"fast","turn_kind":"user_turn","session_id":"s1","retry_count":0}
```

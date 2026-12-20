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
  "retry_count": 0
}
```
- `turn_kind`: `"user_turn"` | `"tool_continuation"` | `"error_retry"`
- `user_pin`: `null` | `"fast"` | `"balanced"` | `"deep"`
- `provider`: `"gemini"` (`"codex"` and `"claude"` return `501 Not Implemented` in Phase 1/2; unknown providers return `400 Bad Request`)

Response (`200 OK`):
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

---

## `swb` CLI (`switchboard-cli`)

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

### `swb tail`
Reads recent entries from the `route_decisions` SQLite table.

```bash
swb tail --db ~/.switchboard/switchboard.db --limit 20
swb tail --limit 10 --json
```

### `swb eval`
Replays a JSONL dataset across three strategies and prints a Markdown comparison table:

1. `static_balanced`: Always selects `Balanced` / `Medium`.
2. `raw_laya`: Uses classifier output directly without abstention fallback or sticky gating.
3. `calibrated_sticky`: Full `Router` with abstention fallback and per-session upward-only sticky escalation.

```bash
swb eval --input eval.jsonl --out report.json
```
Optional flags:
- `--laya-url <url>`: Use `HttpLayaClient` against a live Laya sidecar instead of `MockClassifier::heuristic()`.
- `--min-confidence <f64>`: Confidence threshold (default `0.60`).

Input JSONL format (one object per line):
```json
{"id":"1","task_text":"fix typo","expected_tier":"fast","turn_kind":"user_turn","session_id":"s1","retry_count":0}
```

Reported metrics:
- **Accuracy**: Fraction of rows where `chosen_tier == expected_tier`.
- **Abstention**: Fraction of rows where the strategy abstained.
- **Escalation**: Fraction of rows where the tier escalated upward.
- **Over-routing (Deep on Fast)**: Fraction of `expected_tier = fast` rows routed to `deep`.
- **Under-routing (Fast on Deep)**: Fraction of `expected_tier = deep` rows routed to `fast`.
- **p50 / p95 (ms)**: 50th and 95th percentile classification latency in milliseconds.

# Production Rollout & Rollback Checklist

Switchboard defaults to `shadow_mode = true` so routing decisions are logged to SQLite without altering downstream model selection.

## 1. Pre-Flight Verification

1. Run diagnostics:
   ```bash
   swb doctor
   ```
   Confirm `config`, `sqlite` (`WAL` + `schema_version >= 2`), `providers`, and `laya_endpoint` (if `laya.mode = "http"`) all report `PASS`.

2. Run offline replay evaluation:
   ```bash
   swb eval --input evals/evals.jsonl --out reports/report.json
   ```
   Verify:
   - **Under-routing rate (Fast on Deep)** is within your acceptable threshold (target `< 5%`).
   - **p95 classification latency** fits within the `laya.timeout_ms` budget (default `250ms`).
   - **Abstention rate** is reasonable on ambiguous or mixed-language prompts (abstentions safely fall back to `Balanced`/`Medium`).

3. Inspect live shadow traffic:
   ```bash
   swb stats --since 24h
   swb tail --limit 20
   ```

## 2. Promoting to Active Routing (`shadow_mode = false`)

1. Edit `~/.switchboard/config.toml` (or pass `--no-shadow` to `switchboardd`):
   ```toml
   shadow_mode = false
   ```
2. Restart `switchboardd` and confirm `/health` reports `"shadow_mode": false`.
3. Monitor `swb stats --since 1h` for unexpected spikes in `abstention_rate`, `fallback_rate`, or `p95` latency.

## 3. Immediate Rollback

To revert to shadow mode immediately:
1. Set `shadow_mode = true` in `~/.switchboard/config.toml` and restart `switchboardd` (or remove `--no-shadow`).
2. To override a single noisy session without restarting, pin it explicitly:
   ```bash
   swb pin --session <session_id> --model gemini-2.5-pro --effort high
   ```

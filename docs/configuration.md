# Configuration Reference

## Resolution Order

`switchboardd` loads configuration in the following order (first match wins):

1. `--config <path>` CLI flag (or `SWITCHBOARD_CONFIG` env var)
2. `~/.switchboard/config.toml`
3. `./switchboard.toml`
4. Built-in defaults

CLI flags (`--bind`, `--socket`, `--db`, `--laya-url`, `--no-shadow`) override values loaded from the config file.

## `switchboard.toml` Schema

```toml
# Default: true (advisory logging without enforcing downstream switches)
shadow_mode = true

# TCP bind address (ignored when `socket` is set)
bind = "127.0.0.1:4720"

# Optional Unix domain socket path
# socket = "/Users/you/.switchboard/switchboard.sock"

# Optional SQLite database path (defaults to ~/.switchboard/switchboard.db)
# db = "/Users/you/.switchboard/switchboard.db"

[laya]
# "http" (sidecar), "onnx" (--features local-onnx), or "candle" (--features local-candle)
mode = "http"
url = "http://127.0.0.1:8088"
# model_path = "/Users/you/.switchboard/models/laya/model.onnx"
# tokenizer_path = "/Users/you/.switchboard/models/laya/tokenizer.json"
use_metal = false
timeout_ms = 250
temperature = 1.0
min_confidence = 0.60
min_margin = 0.15
# Optional env var name holding the Laya bearer token (never hardcode secrets)
# bearer_token_env = "SWITCHBOARD_LAYA_TOKEN"

[providers.gemini]
fast_model = "gemini-2.5-flash-lite"
balanced_model = "gemini-2.5-flash"
deep_model = "gemini-2.5-pro"
# fallback_provider = "codex"

[providers.codex]
fast_model = "gpt-5-mini"
balanced_model = "gpt-5-codex"
deep_model = "gpt-5.3-codex"
# fallback_provider = "gemini"

[providers.claude]
fast_model = "claude-haiku-4-5"
balanced_model = "claude-sonnet-4-5"
deep_model = "claude-opus-4-5"
# fallback_provider = "gemini"
```

## Daemon CLI Flags & Environment Variables

| Flag | Env Var | Default | Description |
| --- | --- | --- | --- |
| `--config` | `SWITCHBOARD_CONFIG` | — | Path to `switchboard.toml` |
| `--bind` | `SWITCHBOARD_BIND` | `127.0.0.1:4720` | TCP bind address |
| `--socket` | `SWITCHBOARD_SOCKET` | — | Unix domain socket path |
| `--db` | `SWITCHBOARD_DB` | `~/.switchboard/switchboard.db` | SQLite database path |
| `--token` | `SWITCHBOARD_TOKEN` | `switchboard-dev-token` | Bearer token for `POST /v1/route` & `POST /v1/pin` |
| `--laya-url` | `SWITCHBOARD_LAYA_URL` | — | Overrides `laya.url` and selects `http` mode |
| `--no-shadow` | — | `false` | Sets `shadow_mode = false` |

## Provider Environment Overrides (`GeminiConfig::from_env`)

When loading `GeminiConfig::from_env()` without a TOML file, the following environment variables are checked:

- `SWITCHBOARD_GEMINI_FAST_MODEL` (default `gemini-2.5-flash-lite`)
- `SWITCHBOARD_GEMINI_BALANCED_MODEL` (default `gemini-2.5-flash`)
- `SWITCHBOARD_GEMINI_DEEP_MODEL` (default `gemini-2.5-pro`)

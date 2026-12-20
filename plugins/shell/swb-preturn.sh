#!/bin/sh
# Thin POSIX pre-turn advisory hook wrapping `swb hook` with a hard timeout.
# Usage: echo "Refactor retry loop" | ./swb-preturn.sh [provider] [session_id] [turn_kind]

set -eu

PROVIDER="${1:-gemini}"
SESSION_ID="${2:-shell-session}"
TURN_KIND="${3:-user_turn}"
TIMEOUT_MS="${SWITCHBOARD_HOOK_TIMEOUT_MS:-300}"
FALLBACK_JSON='{"model":null,"abstained":true,"reason":"hook_timeout"}'

if ! command -v swb >/dev/null 2>&1; then
  printf '%s\n' '{"model":null,"abstained":true,"reason":"swb_not_found"}'
  exit 0
fi

# Convert ms to fractional seconds for GNU/BSD timeout if available
TIMEOUT_SEC=$(awk "BEGIN { printf \"%.3f\", ${TIMEOUT_MS} / 1000 }")

if command -v timeout >/dev/null 2>&1; then
  OUT=$(timeout "${TIMEOUT_SEC}" swb hook \
    --provider "${PROVIDER}" \
    --session "${SESSION_ID}" \
    --turn-kind "${TURN_KIND}" 2>/dev/null) || {
    printf '%s\n' "${FALLBACK_JSON}"
    exit 0
  }
  printf '%s\n' "${OUT:-$FALLBACK_JSON}"
  exit 0
fi

# Fallback when `timeout` binary is unavailable
OUT=$(swb hook \
  --provider "${PROVIDER}" \
  --session "${SESSION_ID}" \
  --turn-kind "${TURN_KIND}" 2>/dev/null) || {
  printf '%s\n' "${FALLBACK_JSON}"
  exit 0
}
printf '%s\n' "${OUT:-$FALLBACK_JSON}"

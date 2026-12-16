#!/usr/bin/env bash
# Forward Claude Code PreToolUse / PostToolUse hook JSON to local AgentDog daemon.
# Usage: claude-hook.sh [pre|post]
set -euo pipefail

PHASE="${1:-pre}"
ENDPOINT="${AGENTDOG_URL:-http://127.0.0.1:47291/hooks/claude?phase=${PHASE}}"
PAYLOAD="$(cat)"

# If AgentDog isn't running, fail open so normal work isn't blocked.
RESP_AND_CODE="$(curl -sS --max-time 35 -X POST   -H "Content-Type: application/json"   -w "\n%{http_code}"   --data-binary "${PAYLOAD}"   "${ENDPOINT}" 2>/dev/null || printf '\n000')"

HTTP_CODE="${RESP_AND_CODE##*$'\n'}"
BODY="${RESP_AND_CODE%$'\n'*}"

if [ "${HTTP_CODE}" = "000" ]; then
  exit 0
fi

# 403 means AgentDog / user denied this tool execution.
if [ "${HTTP_CODE}" = "403" ]; then
  echo "${BODY:-Blocked by AgentDog}" >&2
  exit 2
fi

exit 0

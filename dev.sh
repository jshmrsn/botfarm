#!/usr/bin/env bash
set -euo pipefail

PROJECT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
LOCAL_ENV_FILE="$PROJECT_DIR/.env.local"

if [[ -f "$LOCAL_ENV_FILE" ]]; then
  set -a
  # shellcheck disable=SC1090
  source "$LOCAL_ENV_FILE"
  set +a
fi

usage() {
  echo "Usage: ./dev.sh <server|client|agent|agent-rust|agent-kotlin|doctor>"
  echo "Run server, client, and agent in separate terminals for the full local stack."
}

case "${1:-}" in
  server)
    cd "$PROJECT_DIR"
    exec cargo run -p botfarm-server
    ;;
  client)
    cd "$PROJECT_DIR"
    exec cargo run -p botfarm-client
    ;;
  agent|agent-rust)
    cd "$PROJECT_DIR"
    exec cargo run -p botfarm-agent
    ;;
  agent-kotlin)
    cd "$PROJECT_DIR/agent-servers/agent-server-kotlin"
    exec ./gradlew run
    ;;
  doctor)
    if [[ -n "${BOTFARM_OPENAI_API_KEY:-}" ]]; then
      echo "OpenAI API key: configured through .env.local"
    else
      echo "OpenAI API key: missing (set BOTFARM_OPENAI_API_KEY in .env.local)" >&2
      exit 1
    fi
    echo "Simulation server: ${BOTFARM_SERVER_URL:-http://127.0.0.1:5001}"
    echo "Agent endpoint: ${BOTFARM_AGENT_SERVER_ENDPOINT:-http://127.0.0.1:5002}"
    echo "OpenAI model: ${BOTFARM_OPENAI_MODEL:-gpt-5.6-luna}"
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac

#!/usr/bin/env bash
# DesktopMax memory stack — first-time Docker initialization
# Idempotent: safe to run multiple times.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DOCKER_DIR="${ROOT_DIR}/docker"
ENV_FILE="${DOCKER_DIR}/.env"
ENV_EXAMPLE="${DOCKER_DIR}/.env.example"
CONFIG_FILE="${ROOT_DIR}/desktopmax.toml"
CONFIG_EXAMPLE="${ROOT_DIR}/config.example.toml"
PORT="${MEMORY_DB_PORT:-15433}"
HOST="${MEMORY_DB_HOST:-127.0.0.1}"
MAX_WAIT=90

red() { printf '\033[0;31m%s\033[0m\n' "$*"; }
green() { printf '\033[0;32m%s\033[0m\n' "$*"; }
yellow() { printf '\033[0;33m%s\033[0m\n' "$*"; }

need_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    red "Missing required command: $1"
    exit 1
  fi
}

compose() {
  if docker compose version >/dev/null 2>&1; then
    docker compose -f "${DOCKER_DIR}/docker-compose.yml" --env-file "${ENV_FILE}" "$@"
  elif command -v docker-compose >/dev/null 2>&1; then
    docker-compose -f "${DOCKER_DIR}/docker-compose.yml" --env-file "${ENV_FILE}" "$@"
  else
    red "Neither 'docker compose' nor 'docker-compose' is available."
    exit 1
  fi
}

port_in_use() {
  if command -v lsof >/dev/null 2>&1; then
    lsof -iTCP:"${PORT}" -sTCP:LISTEN -P -n >/dev/null 2>&1
  elif command -v nc >/dev/null 2>&1; then
    nc -z "${HOST}" "${PORT}" >/dev/null 2>&1
  else
    return 1
  fi
}

wait_for_db() {
  local elapsed=0
  yellow "Waiting for PostgreSQL on ${HOST}:${PORT} (max ${MAX_WAIT}s)..."
  while [ "$elapsed" -lt "$MAX_WAIT" ]; do
    if compose exec -T memory-db pg_isready -U "${POSTGRES_USER:-desktopmax}" -d "${POSTGRES_DB:-desktopmax_memory}" >/dev/null 2>&1; then
      return 0
    fi
    sleep 2
    elapsed=$((elapsed + 2))
  done
  red "Database did not become ready within ${MAX_WAIT}s."
  compose logs --tail=40 memory-db || true
  exit 1
}

verify_schema() {
  compose exec -T memory-db psql -U "${POSTGRES_USER:-desktopmax}" -d "${POSTGRES_DB:-desktopmax_memory}" -v ON_ERROR_STOP=1 -c \
    "SELECT version FROM schema_migrations ORDER BY version DESC LIMIT 1;" >/dev/null
}

write_config_snippet() {
  local db_url="postgres://${POSTGRES_USER:-desktopmax}:${POSTGRES_PASSWORD:-desktopmax}@${HOST}:${PORT}/${POSTGRES_DB:-desktopmax_memory}"
  if [ -f "${CONFIG_FILE}" ]; then
    if grep -q '^\[memory\]' "${CONFIG_FILE}"; then
      yellow "desktopmax.toml already has [memory] — leaving user edits intact."
      yellow "Ensure database_url = \"${db_url}\""
    else
      cat >> "${CONFIG_FILE}" <<EOF

[memory]
enabled = true
database_url = "${db_url}"
extract_after_turn = true
inject_into_prompt = true
max_injected_facts = 24
max_injected_episodes = 6
EOF
      green "Appended [memory] section to desktopmax.toml"
    fi
  elif [ -f "${CONFIG_EXAMPLE}" ]; then
    cp "${CONFIG_EXAMPLE}" "${CONFIG_FILE}"
    cat >> "${CONFIG_FILE}" <<EOF

[memory]
enabled = true
database_url = "${db_url}"
extract_after_turn = true
inject_into_prompt = true
max_injected_facts = 24
max_injected_episodes = 6
EOF
    green "Created desktopmax.toml from config.example.toml with memory settings"
  else
    yellow "No desktopmax.toml found. Set DESKTOPMAX_MEMORY_URL=${db_url}"
  fi
}

main() {
  green "DesktopMax memory setup"
  need_cmd docker

  if ! docker info >/dev/null 2>&1; then
    red "Docker daemon is not running. Start Docker Desktop and retry."
    exit 1
  fi

  if [ ! -f "${ENV_FILE}" ]; then
    cp "${ENV_EXAMPLE}" "${ENV_FILE}"
    green "Created ${ENV_FILE} from example"
  else
    yellow "Using existing ${ENV_FILE}"
  fi

  # shellcheck disable=SC1090
  set -a && source "${ENV_FILE}" && set +a

  if port_in_use; then
  if compose ps --status running 2>/dev/null | grep -q memory-db; then
      yellow "Port ${PORT} in use by DesktopMax memory container — continuing"
    else
      red "Port ${HOST}:${PORT} is already in use by another process."
      red "Set MEMORY_DB_PORT in docker/.env to a free port and re-run."
      exit 1
    fi
  fi

  yellow "Pulling image and starting memory-db..."
  compose pull memory-db 2>/dev/null || true
  compose up -d memory-db

  wait_for_db

  if verify_schema; then
    green "Schema verified (schema_migrations present)"
  else
    red "Schema verification failed. If this is a corrupted volume, reset with:"
    red "  cd docker && docker compose down -v && cd .. && ./scripts/setup-memory.sh"
    exit 1
  fi

  write_config_snippet

  green "Memory stack ready."
  echo ""
  echo "  Database: postgres://${POSTGRES_USER:-desktopmax}:***@${HOST}:${PORT}/${POSTGRES_DB:-desktopmax_memory}"
  echo "  Logs:     cd docker && docker compose logs -f memory-db"
  echo "  Stop:     cd docker && docker compose stop"
  echo "  Reset:    cd docker && docker compose down -v"
  echo ""
  echo "Test: cargo run -p desktopmax-cli -- memory status"
}

main "$@"

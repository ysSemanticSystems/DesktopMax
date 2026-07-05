#!/usr/bin/env bash
# Apply memory schema migrations to an EXISTING DesktopMax memory volume.
# Fresh installs get migrations via docker-entrypoint-initdb.d automatically.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DOCKER_DIR="${ROOT_DIR}/docker"
ENV_FILE="${DOCKER_DIR}/.env"

if [ ! -f "${ENV_FILE}" ]; then
  echo "Missing ${ENV_FILE}. Run ./scripts/setup-memory.sh first."
  exit 1
fi

# shellcheck disable=SC1090
set -a && source "${ENV_FILE}" && set +a

compose() {
  docker compose -f "${DOCKER_DIR}/docker-compose.yml" --env-file "${ENV_FILE}" "$@"
}

if ! compose ps --status running 2>/dev/null | grep -q memory-db; then
  echo "memory-db container is not running. Start with ./scripts/setup-memory.sh"
  exit 1
fi

for f in "${DOCKER_DIR}"/init/*.sql; do
  echo "Applying $(basename "$f")..."
  compose exec -T memory-db psql \
    -U "${POSTGRES_USER:-desktopmax}" \
    -d "${POSTGRES_DB:-desktopmax_memory}" \
    -v ON_ERROR_STOP=1 < "$f"
done

echo "Migrations applied."

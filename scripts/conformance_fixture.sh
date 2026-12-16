#!/usr/bin/env bash
# Run the full suite against a disposable database.
#
# `cargo test --locked` fails closed on a clean checkout: the conformance tests
# require CONFORMANCE_DATABASE_URL and ALLOW_DESTRUCTIVE_TEST_RESET, because they
# drop and recreate schema. That guard is correct, but it made the suite
# impossible to run without reverse engineering the fixture (nexus#913).
#
#   ./scripts/conformance_fixture.sh test     # up, test, down
#   ./scripts/conformance_fixture.sh up       # start the container only
#   ./scripts/conformance_fixture.sh env      # print the environment it exports
#   ./scripts/conformance_fixture.sh down     # remove the container
#
# Uses the `conformance` service in docker-compose.yml. Override the image with
# CONFORMANCE_PG_IMAGE, or point at an existing server by setting
# CONFORMANCE_DATABASE_URL and running `test` with `--no-start`.
set -euo pipefail

readonly SERVICE="conformance"
readonly PORT="${CONFORMANCE_PORT:-5433}"
readonly URL="postgres://conformance:conformance-fixture-only@127.0.0.1:${PORT}/conformance_test"

compose() {
  docker compose -f "$(dirname "$0")/../docker-compose.yml" "$@"
}

up() {
  compose up -d --wait "$SERVICE"
}

down() {
  compose down --volumes --remove-orphans >/dev/null 2>&1 || true
}

print_env() {
  printf 'export CONFORMANCE_DATABASE_URL=%s\n' "$URL"
  printf 'export ALLOW_DESTRUCTIVE_TEST_RESET=true\n'
}

run_tests() {
  local start="${1:-start}"
  if [ "$start" = "start" ]; then
    trap down EXIT
    up
  fi
  # Unset inherited libpq variables: a developer shell with PGHOST or PGDATABASE
  # set would otherwise silently redirect the destructive tests elsewhere.
  env -u PGHOST -u PGPORT -u PGUSER -u PGPASSWORD -u PGDATABASE \
    CONFORMANCE_DATABASE_URL="$URL" \
    ALLOW_DESTRUCTIVE_TEST_RESET=true \
    cargo test --locked --no-fail-fast "$@"
}

case "${1:-test}" in
  up) up ;;
  down) down ;;
  env) print_env ;;
  test) shift || true; run_tests start ;;
  test-existing) shift || true; run_tests skip ;;
  *) echo "usage: $0 {test|test-existing|up|down|env}" >&2; exit 2 ;;
esac

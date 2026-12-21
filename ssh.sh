#!/usr/bin/env bash
set -euo pipefail

USER_NAME="${1:-tess}"
PORT="${SSH_PORT:-2222}"
shift || true

exec ssh \
    -p "$PORT" \
    -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null \
    "${USER_NAME}@127.0.0.1" \
    "$@"

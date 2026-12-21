#!/usr/bin/env bash
set -euo pipefail

USER_NAME="${1:-tess}"
PORT="${2:-2222}"
KEY="${SSH_KEY:-$HOME/.ssh/id_ed25519.pub}"

if [[ ! -f "$KEY" ]]; then
    echo "error: SSH public key not found at $KEY" >&2
    exit 1
fi

exec ssh-copy-id \
    -i "$KEY" \
    -p "$PORT" \
    -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null \
    "${USER_NAME}@127.0.0.1"

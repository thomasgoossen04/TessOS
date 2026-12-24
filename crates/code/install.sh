#!/bin/sh
# Builds tess-code and installs it for the current user, on any Linux system. Needs no root.
# `install.sh --uninstall` removes it again and keeps the projects.
set -eu
root=$(realpath "$(dirname "$0")/../..")
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"

case "${1:-}" in
"") ;;
--uninstall)
    rm -f "$bin/tess-code" "$bin/tess-code-executor" "$apps/tess-code.desktop"
    echo "Removed. Your projects are still in ~/.local/share/tessos/code."
    exit 0
    ;;
*)
    echo "usage: install.sh [--uninstall]" >&2
    exit 2
    ;;
esac

for program in cargo git; do
    command -v "$program" >/dev/null || {
        echo "$program is missing" >&2
        exit 1
    }
done

cargo build --release --locked --package tess-code --package tess-code-executor \
    --manifest-path "$root/Cargo.toml" --target-dir "$root/target"
# The app sends the executor to devices with the same system.
install -Dm755 "$root/target/release/tess-code" "$root/target/release/tess-code-executor" -t "$bin"
# A launcher may not have ~/.local/bin in its PATH.
mkdir -p "$apps"
sed "s|^Exec=.*|Exec=\"$bin/tess-code\"|" "$root/crates/code/files/tess-code.desktop" \
    >"$apps/tess-code.desktop"

echo "Installed $bin/tess-code"
if ! ldconfig -p 2>/dev/null | grep -q 'libghostty-vt\.so\.1'; then
    echo "The terminals also need libghostty-vt; on Arch: sudo pacman -S libghostty-vt"
fi

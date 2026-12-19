#!/bin/bash
# Run by pacman after Hyprland or a library it is built on changes: compiles the shipped plugin for
# the Hyprland that is installed.
set -euo pipefail
if [[ $(pacman -Q tess-titlebars) == *:* ]]; then
    echo "Title bars are forked and built by tess: after a Hyprland update, run 'tess update'."
    exit 0
fi
library=/usr/lib/tessos/tess-titlebars.so
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
/usr/share/tessos/source/plugins/titlebars/build.sh /usr/include "$work/tess-titlebars.so"
# Renamed into place, so that a running Hyprland keeps the library it loaded.
install -m755 "$work/tess-titlebars.so" "$library.new"
mv "$library.new" "$library"

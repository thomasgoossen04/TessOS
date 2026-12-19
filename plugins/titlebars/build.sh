#!/bin/bash
# Compiles the plugin for the Hyprland whose headers are in $1, into the library $2.
set -euo pipefail
include=$1
# Word splitting of the flags is wanted.
read -ra flags <<<"$(pkg-config --cflags cairo egl glesv2 libdrm libinput libudev lua pango \
    pangocairo pixman-1 wayland-server xkbcommon)"
read -ra ldflags <<<"${LDFLAGS:-}"
source_dir=$(dirname "$(realpath "$0")")
g++ -std=c++2b -shared -fPIC -O2 --no-gnu-unique -Wall -Wno-c++11-narrowing \
    -ffile-prefix-map="$source_dir"=. -ffile-prefix-map="$include"=/usr/include \
    -I"$include" -I"$include/hyprland" -I"$include/hyprland/protocols" \
    -I"$include/hyprland/src" "${flags[@]}" "${ldflags[@]}" \
    "$source_dir/titlebars.cpp" -lcairo -o "$2"

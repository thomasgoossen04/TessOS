# The root login on the first virtual terminal starts the setup wizard's graphical session.
if [ "$(tty)" = /dev/tty1 ] && [ -z "${WAYLAND_DISPLAY-}" ]; then
    start-hyprland -- --i-am-really-stupid -c /etc/tessos/setup-session.lua
fi

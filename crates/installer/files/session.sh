# A login on the first virtual terminal starts the graphical session.
if [ "$(tty)" = /dev/tty1 ] && [ "$(id -u)" -ne 0 ] && [ -z "${WAYLAND_DISPLAY-}" ]; then
    exec start-hyprland
fi

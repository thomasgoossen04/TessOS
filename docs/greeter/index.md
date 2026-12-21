# The login screen

`tess-greeter` is the login screen, a greeter for [greetd](https://sr.ht/~kennylevinsen/greetd/) in
the theme chosen during the installation.

## How a login goes

The user and the session are picked from lists. Users are the people in `/etc/passwd` (id 1000 and
up with a login shell), so one added with `useradd -m` and `passwd` appears by itself. Sessions are
the Wayland entries in `/usr/share/wayland-sessions` and `/usr/local/share/wayland-sessions`, which
desktops install; X11 sessions are not listed. The last login is preselected, kept in
`/var/lib/tess-greeter/last`.

With "one password" chosen during the installation, greetd starts the owner's Hyprland session once
after each start without showing the greeter (`initial_session` in `/etc/greetd/config.toml`; remove
it to turn this off). The disk passphrase has then already been asked for.

greetd runs on the first terminal and shows the greeter in a Hyprland session of its own, as the
user `greeter` (`/etc/greetd/config.toml`, `/etc/tessos/greeter.lua`, home
`/var/lib/tess-greeter`). The keyboard starts in the password field. Once greetd accepts the
password, the greeter asks it for the chosen session and exits, and greetd starts it.

The keyboard layout is the one chosen during the installation or, later, in
[Settings → Keyboard & mouse](../settings/index.md#keyboard--mouse).

## When it fails

`Ctrl+Alt+F2` gives a text console to log in on. The greeter's output is in
`/tmp/tess-greeter.log`.

## Trying it

```sh
cargo run -p tess-greeter -- --simulate
```

This shows the screen in a window. The password `wrong` is refused and any other one closes it.

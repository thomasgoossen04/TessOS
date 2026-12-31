# The login screen

`tess-greeter` is the login screen, a greeter for [greetd](https://sr.ht/~kennylevinsen/greetd/) in
the theme chosen during the installation.

## How a login goes

The user and the session are picked from lists. Users are the people in `/etc/passwd` (id 1000 and
up with a login shell), so one added with `useradd -m` and `passwd` appears by itself. Sessions are
the Wayland entries in `/usr/share/wayland-sessions` and `/usr/local/share/wayland-sessions`, which
desktops install; X11 sessions are not listed. The last login is preselected, kept in
`/var/lib/tess-greeter/last`.

With "one password" chosen during the installation, greetd starts the owner's session once
after each start without showing the greeter (`initial_session` in `/etc/greetd/config.toml`; remove
it to turn this off). The disk passphrase has then already been asked for.

greetd runs on the first terminal and shows the greeter in a Hyprland session of its own, as the
user `greeter` (`/etc/greetd/config.toml`, `/etc/tessos/greeter.lua`, home
`/var/lib/tess-greeter`). The keyboard starts in the password field and goes back to it after
another user is picked, which also empties it, and after a wrong password. Logging in without a user
name or a password says which is missing. Once greetd accepts the password, the greeter asks it for
the chosen session and exits, and greetd starts it.

The keyboard layout is the one chosen during the installation or, later, in
[Settings → Keyboard & mouse](../settings/index.md#keyboard--mouse).

## Shutting down and restarting

Two small buttons in the corner shut the computer down and restart it, after a confirmation that
starts on Cancel. They run `systemctl --no-ask-password poweroff` or `reboot`, so logind decides
whether the user `greeter` may: when it refuses, for example because others are logged in, the screen
shows why.

## Changing the compositor

The Hyprland session and Tess Compositor's run inside `tess-greeter session <id>`, so that the
compositor can change without a new login. It starts the compositor and waits. When that
ends and `$XDG_RUNTIME_DIR/tess-session-next` names a session, it ends the programs that are left and
starts that one. [Settings](../settings/index.md#compositor) writes that file.

Settings also writes `$XDG_RUNTIME_DIR/tess-session-apps`: every program that had a window, with the
folder and the words it was started with, and its workspace. Once the next compositor answers on its
socket, the session asks it to start each of them on that workspace, without going there. They start
as new: what a program had open and didn't save is gone. A program in a sandbox, such as a Flatpak, is
left out, since its files aren't the ones the session sees.

An automatic login starts what `~/.local/state/tessos/session` names. A compositor that hangs or shows
a black screen can't report that, so the file says Hyprland while Tess Compositor has yet to prove
itself, and cutting the power leads back to Hyprland:

- The first time a version of Tess Compositor runs, a window asks whether to keep it. The file names it
  once the owner says so. Without an answer within a minute the session goes back to Hyprland, also
  when the compositor is frozen. A timer alone would not do, since a black screen can last a minute too.
- A version that was kept before (`tess-compositor-kept` beside that file) is named again after it has
  run for a minute and still answers.

When Tess Compositor ends with an error, the session is over, with everything in it: the login screen says so and has
Hyprland chosen, and the next automatic login starts Hyprland too. Nothing starts Tess Compositor
again by itself, so it can't fail in a circle. `/tmp/tess-session-failed-<uid>` tells the login
screen, which is another user and believes only a file that belongs to that uid. The compositor's messages are in `~/.local/state/tessos/tess-compositor.log`.

## When it fails

`Ctrl+Alt+F2` gives a text console to log in on. The greeter's output is in
`/tmp/tess-greeter.log`.

## Trying it

```sh
cargo run -p tess-greeter -- --simulate
```

This shows the screen in a window. The password `wrong` is refused and any other one closes it.
Shutting down and restarting do nothing.

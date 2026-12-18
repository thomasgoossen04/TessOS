# The login screen

`tess-greeter` is the login screen, a greeter for [greetd](https://sr.ht/~kennylevinsen/greetd/) in
the theme chosen during the installation.

## How a login goes

greetd runs on the first terminal and shows the greeter in a Hyprland session of its own, as the
user `greeter` (`/etc/greetd/config.toml`, `/etc/tessos/greeter.lua`, home
`/var/lib/tess-greeter`). The user name is filled in with the first person in `/etc/passwd`, and the
keyboard starts in the password field. Once greetd accepts the password, the greeter asks it for
`start-hyprland` and exits, and greetd starts the owner's session.

The keyboard layout is the one chosen during the installation.

## When it fails

`Ctrl+Alt+F2` gives a text console to log in on. The greeter's output is in
`/tmp/tess-greeter.log`.

## Trying it

```sh
cargo run -p tess-greeter -- --simulate
```

This shows the screen in a window. The password `wrong` is refused and any other one closes it.

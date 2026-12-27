---
name: tess-music
description: The music plugin - what plays in Spotify, other music apps and browsers, shown in the bar, its popup, the lock screen, a widget and notifications, and the owner's Spotify library. Use when using or changing anything in crates/music or pkg/tess-music, or how a player is read or controlled.
---

# tess-music

What it does, its settings and commands: [the docs](../../../docs/music/index.md).

## The library

- `src/players.rs`: the players on the session bus (MPRIS). `read` once, `watch` until told to stop,
  `send` a `Command`. The order is the one of every place that shows a player.
- `src/feed.rs`: `Feed`, which a view polls: the players and the picture, read on threads.
  `Feed::sample` is for simulation and tests.
- `src/art.rs`: loads a cover from a file or the web and scales it with ImageMagick.
- `src/volume.rs`: a player's volume, over `pw-dump` and `wpctl`. It finds the stream by process, or
  by name, since a browser plays from a process of its own.
- `src/config.rs`: `music.conf`.
- `src/ui.rs`: the cover and the round buttons.
- `src/spotify/`: the Web API over `curl` (`http.rs`), the sign-in with PKCE and the keyring
  (`auth.rs`), and what the popup asks for (`mod.rs`).

The program: `src/main.rs` (commands, texts of the lock screen, the widget's section), `src/widget.rs`
and `src/notify.rs`.

The bar's module and popup are in `crates/bar` (`render_media`, `src/popup/media.rs`,
`src/popup/spotify.rs`), since the bar draws its own modules. The media keys are in
`crates/notifications/src/media.rs` and the page in `crates/settings/src/music.rs`.
`pkg/tess-music` has the manifest, the hooks and the `hyprlock.conf` for the lock screen.

## Invariants

- **Keep AI away from Spotify's library.** No command, tool or skill of Tess may read or control what
  is in `src/spotify`: Spotify's terms forbid it, and the owner's app would be blocked. The commands
  that go over MPRIS are fine.
- Write nothing from Spotify's API to disk. Name Spotify beside it, and link each item to its page.
- Titles come from web pages. They are escaped for the lock screen, whose text is Pango markup, and
  follow `--` in commands.
- Tokens go to `curl` and `secret-tool` on standard input, never in arguments.
- Spotify may answer a refresh with another refresh token, after which the old one doesn't work.
  It is stored at once, under a lock.
- D-Bus, PipeWire, pictures and Spotify are slow: keep them off the thread that draws.

## Changing it

`cargo test -p tess-music -p tess-bar`. `cargo run -p tess-bar -- --simulate` has the module in a
made-up bar, `--simulate popup media` the popup, and `cargo run -p tess-music -- --simulate` the
widget. `tess-music status` only reads, so it can run anywhere. Try the lock screen, the hooks and the
media keys in the VM.

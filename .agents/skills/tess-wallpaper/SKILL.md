---
name: tess-wallpaper
description: The wallpaper of every monitor - pictures, videos, live scenes and Wallpaper Engine, when they pause, and the catalog of videos to download. Use when using or changing anything in crates/wallpaper, assets/live-wallpapers, pkg/tess-wallpaper-engine or pkg/linux-wallpaperengine.
---

# tess-wallpaper

What it shows, its settings and the catalog: [the docs](../../../docs/wallpaper/index.md). The Wallpaper
Engine plugin: [its page](../../../docs/wallpaper/engine.md).

## Modules

The library is what `tess-setup` and `tess-settings` share with the service:

- `src/lib.rs`: `start()` starts the service; a second one ends at once.
- `src/config.rs`: `Config` (`wallpaper.conf`), `Source`, what a monitor shows, and `Playback`, how it is
  played. `Config::load`
  falls back to the picture in setup's `completed.json`.
- `src/scenes.rs`: `Scene` and its shaders in one `g1::gpu::shader!` module. `Scene::draw` gives an
  element with one still frame, so whoever shows it sets the pace. `saver` draws the
  [OLED screen saver](../../../docs/oled/index.md#screen-saver) the same way. It is no `Scene`, so it
  isn't offered as a wallpaper.
- `src/catalog.rs`: `Item`, `parse`, `Item::download` (curl, then `sha256sum` or `sha1sum`), `tidy`.
- `src/engine.rs`: `library` and `find`, the wallpapers of Wallpaper Engine in Steam's folders, and
  `Wallpaper::check`, which has the renderer read one. `Property` is what can be changed of a scene, and
  `Property::now` its value with the owner's changes.

The program:

- `src/main.rs`: the command line and `serve`, a loop over monitors, config and players. `source`
  puts the [OLED protection](../../../docs/oled/index.md#wallpaper) before the config.
- `src/player.rs`: `spec` gives the program for a source: `swaybg` for a picture, `mpvpaper` for a
  video, `tess-wallpaper --live` for a scene; `engine` does for a wallpaper of Wallpaper Engine.
  `Player` starts, restarts and pauses it.
- `src/live.rs`: a scene on a background layer surface, the screen saver on an overlay one (namespace
  `tess-saver`, which a rule in `session.lua` names), or either in a window with `--window`.
- `src/desktop.rs`: what Hyprland's socket says about windows and the lock. The battery is
  `tess_shell::battery`'s.

## How it's built

- One player per monitor, so a broken file takes down only its own. One that ends within 30 seconds
  four times in a row is left closed until its source changes.
- The last player stays 1.2 seconds under a new one, which needs a moment to draw.
- A video is paused over mpv's socket `$XDG_RUNTIME_DIR/tess-wallpaper-<monitor>.sock`, a scene and
  `linux-wallpaperengine` with `pause` and `play` on the standard input. The end of that input ends them.
- An update is noticed by `replaced`, and the service executes the new program in its place after closing
  its players. It waits for a second look, so pacman is done.
- Only one service runs per Wayland display, through a file lock in `$XDG_RUNTIME_DIR`.
- Under another compositor than Hyprland nothing counts as covered or locked.

## Changing it

- A new scene is a variant of `Scene` and a `#[fragment]` with its slug as the name. Mix its colors
  over the canvas so it also works in light themes.
- In shaders, `hash` folds its value instead of wrapping it. With a plain `fract`, rounding draws
  seams between the cells of the noise.
- A new key of the config goes into `parse`, `text`, their test, the docs and the Wallpaper page of
  `tess-settings`.
- Scenes of Wallpaper Engine need `--control`, `--speed` and `--resolution` in the renderer, which
  `pkg/linux-wallpaperengine` patches in. After raising its `_commit`, check that all patches apply and that
  it still pauses.
- A packed scene is named after its scene file (`gifscene.pkg` for `gifscene.json`).
- `project.json` is written by strangers: paths from it go through `inside`, ids through `is_id`,
  names of properties through `is_property`, and values through `Property::takes`.
- mpv reads none of the owner's config (`no-config`), so options belong in `player::spec`.
- Wikimedia turns away clients that ask too much with status 429 and a long wait, which
  `--retry-max-time` keeps short.
- `cargo test -p tess-wallpaper` checks the config, the catalog, pausing and the players without a
  display. `cargo run -p tess-wallpaper -- --live rain --window` shows a scene,
  and `-- --saver --window` the screen saver. The saver's canvas is black in every theme, and
  everything in it has to keep moving.

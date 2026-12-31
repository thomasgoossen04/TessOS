# Tess Compositor

`tess-compositor` is an experimental Wayland compositor in Rust on
[Smithay](https://github.com/Smithay/smithay). Hyprland is the desktop TessOS installs and starts. The
package `tess-compositor` adds this one as a second session, which Settings installs when the owner
[changes to it](../settings/index.md#compositor). If it fails, the
[login screen](../greeter/index.md#changing-the-compositor) chooses Hyprland.

It runs the same config as Hyprland and answers `hyprctl`, so themes, shortcuts, display settings,
window rules and the TessOS apps need no second version. `src/lua.rs` loads the system's `liblua`, and
`src/prelude.lua` gives the config its `hl` table. An unknown `hl` function is reported and has no
effect.

## Starting it

| Command | What it does |
|---------|--------------|
| `tess-compositor` | runs on the monitors of a terminal of its own (DRM, libinput and a seat from libseat) |
| `tess-compositor --headless 1920x1080,1280x720` | runs with screens in memory, for tests |
| `tess-compositor --verify-config` | reads the config and prints what is wrong with it |

`-c <file>` names another config and `--no-xwayland` leaves X11 programs out. `TESS_COMPOSITOR_LOG`
(`error`, `warn`, `info`, `debug`) says how much goes to stderr, `AQ_DRM_DEVICES` which graphics cards
are used, as with Hyprland, and `TESS_COMPOSITOR_RENDER_NODE` which one draws a headless screen.

## Modules

These know nothing of Wayland, so plain tests cover their rules:

| Module | What it does |
|--------|--------------|
| `desk` | monitors, workspaces, windows, groups, their order and the focus, as plain data |
| `tiling` | the dwindle, master, scrolling and monocle layouts |
| `anim` | bezier curves and values that glide |
| `config`, `options` | shortcuts, rules and monitors from the config, and every option with its default |
| `pattern` | the regular expressions of window and layer rules |
| `value` | data between Lua and the compositor, and its JSON |

These make a compositor of them:

| Module | What it does |
|--------|--------------|
| `state` | `State`, which holds everything, and `settle`, which ends each round of the event loop |
| `session` | reading the config and noticing changes, starting programs, timers, staying awake |
| `shell` | windows, popups and panels: opening, placing and closing them |
| `x11` | X11 programs, through Xwayland |
| `focus`, `input` | the keyboard, the mouse, touch, pens, gestures, shortcuts and dragging windows |
| `dispatch` | the actions of `hl.dsp` |
| `query`, `ipc` | what `hl.get_*` and `hyprctl` answer, and Hyprland's two sockets |
| `protocols`, `wayland` | the protocols that need little, and what the ones written here share |
| `capture` | screenshots, recording and screen sharing |
| `lists`, `heads`, `pointers` | taskbars, display settings and remote desktops |
| `gamma`, `extras` | colors of monitors, global shortcuts, focus grabs and other small protocols |
| `outputs`, `backend` | choosing modes and places of monitors, and the graphics cards behind them |
| `render`, `paint`, `blur` | what a frame consists of, how a part of it is drawn, and glass |
| `filter` | `decoration.screen_shader`, the shader of the owner over every finished picture |
| `timing` | modes that a monitor doesn't list, made by VESA's rules or from a `modeline` |
| `titlebar`, `text`, `cursor`, `notice` | title bars, their text, the mouse pointer and messages on the screen |

## How a frame is made

Everything on a screen is a `Part`, from the front to the back. Smithay compares them with the last
frame and draws only where something changed, or nothing at all. A part changes its `commit` when it
looks different, so what forgets that stays as it was on the screen.

- Glass is blurred again only if something behind it changed. All glass that shows just the wallpaper
  shares one blurred picture of it.
- One OpenGL ES renderer on the first graphics card draws every monitor. A fullscreen window goes to
  the monitor without being drawn at all if the monitor takes its buffer.
- Windows and their title bars share one rounded clip.
- The six shaders are GLSL and not g1's `shader!`: Smithay compiles `rounded.frag`, `frost.frag` and
  `shape.frag` itself, with its own vertex shader and variants, and the other three are GLSL so there
  is one way of writing them.

Smithay calls some handlers while it holds the pointer or the keyboard (`cursor_image`, the ends of
drag and drop). Asking for the pointer's place there waits forever. Such a handler sets a mark, and
`settle` does the work.

- Smithay's fence after every texture is off (`renderer` in `src/backend.rs`). It is for several
  OpenGL contexts that share textures, and each fence sends the work so far to the graphics card,
  which more than doubled the processor time of a frame.

## Measured against Hyprland

`crates/compositor/measure.py` runs in either desktop, for about half a minute, and prints the
compositor's memory and what it does while nothing happens, while a window redraws all the time, and
with glass over that window. With tess-compositor 0.1.2 and Hyprland 0.57.2 in a virtual machine with
one monitor of 1920x1080 at 75 Hz, the bar, the taskbar, a wallpaper and the same config:

| | Tess Compositor | Hyprland |
|---|---|---|
| memory (PSS) of the idle desktop | 58 MiB | 144 MiB |
| of that, its own data (`Pss_Anon`) | 23 MiB | 94 MiB |
| processor while nothing happens | 0.0 % | 0.0 % |
| processor time of a frame, one window | 0.35 ms | 0.51 ms |
| the same with glass over it | 0.40 ms | 0.61 ms |
| time between frames, median and 99% | 13.3 and 13.6 ms | 13.3 and 13.6 ms |

The processor times differ by about 0.1 ms between runs. Memory on the graphics card isn't in these
numbers, and a virtual machine makes work for the card dearer than a real one does.

## Protocols

Besides what Smithay has, these are written here. Programs in a sandbox (with a security context)
are not offered them.

| For | Protocols |
|-----|-----------|
| pictures of the screen | `zwlr_screencopy`, `ext_image_copy_capture`, `hyprland_toplevel_export`, `hyprland_workspace_image_capture_source` |
| lists of windows and workspaces | `zwlr_foreign_toplevel_management`, `ext_workspace`, `hyprland_toplevel_mapping` |
| monitors | `zwlr_output_management`, `zwlr_output_power_management`, `zwlr_gamma_control`, `hyprland_ctm_control` |
| input | `zwlr_virtual_pointer`, `wp_pointer_warp`, `hyprland_global_shortcuts`, `hyprland_focus_grab` |
| surfaces | `hyprland_surface`, `ext_background_effect` |
| the lock | `hyprland_lock_notify` |

- A headset (a connector the kernel marks `non-desktop`) is no monitor of the desktop. Programs
  outside a sandbox get it with Smithay's `wp_drm_lease_device`, with an output of the card that
  no monitor uses, and the desktop takes that output back when the program lets go.
- A picture of a part of a monitor goes through shared memory; whole ones can stay on the graphics
  card.
- A workspace is recorded as its monitor would show it, also while another one is there: with the
  panels, the wallpaper and the pinned windows, or as its windows alone on nothing.
- Windows and panels with the rule `no_screen_share` are black or missing in pictures.
- Color matrices only scale red, green and blue, since a monitor's gamma table can't mix them.
- `ext_background_effect` blurs behind the whole surface, whatever region was asked for.

The files in `crates/compositor/protocols/` are from
[hyprland-protocols](https://github.com/hyprwm/hyprland-protocols), under the license in each.

## What Hyprland does and this doesn't

Every option, function and action of Hyprland's config is known, so a config that Hyprland reads is
read here without an error. Not all of it has an effect:

- **HDR and color management** (`wp_color_management`, `render.cm_*`, ICC profiles). Smithay draws
  every surface as sRGB with its own shaders and sets no HDR property on a monitor.
- **Tearing** (`general.allow_tearing`, `wp_tearing_control`). Smithay's page flip always waits for
  the monitor.
- **The blur kinds after the first** (`decoration.blur.variant` and the options of each kind),
  **motion blur** and **wobbling windows**. They are looks of Hyprland's own shaders; glass here is
  always the first kind.
- **Sharing the keyboard and mouse with another computer** (`hyprland_input_capture`,
  `input_capture.*`). The input goes to the other side in libei's protocol, which nothing here speaks.
- **`hl.dsp.force_idle`**. Smithay's idle notifier can't be told that time has passed.
- **`debug.*`, `ecosystem.*`, `opengl.*`, `quirks.*` and `experimental.*`**, which are about
  Hyprland's own renderer, messages and news.

## Hyprland's words

`hyprctl descriptions` answers with what Hyprland says about each option. `src/descriptions.tsv` holds
those texts, the range of each option and the names of its values, from Hyprland and under its
license, which is at the top of the file. A test keeps it and `options.rs` to the same options.

## Smithay

Smithay's crates are allowed in this member alone, by its section in `deps.allow`; the dependency
audit refuses them everywhere else, g1 included.

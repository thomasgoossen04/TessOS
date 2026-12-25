---
name: tess-search
description: Spotlight search widget (Alt+Space) with pluggable built-in and custom script providers. Use when using or changing anything in crates/search.
---

# tess-search

The config format, built-in providers, custom script providers and keyboard shortcuts:
[the docs](../../../docs/search/index.md).

## Modules

- `src/lib.rs`: public module exports and `ensure_shell_conf_section`, used by `tess-setup` to keep
  `[search]` in `~/.config/tessos/shell.conf`.
- `src/config.rs`: `~/.config/tessos/search.conf` INI parser, default template, provider ordering,
  enable/disable flags and custom script provider definitions.
- `src/match_score.rs`: case-insensitive exact, prefix, word-boundary, substring and fuzzy scorer.
- `src/provider.rs`: `Provider` trait, `ResultItem`, `Outcome`, `ParsedQuery` (`/prefix`, `=`, `>`),
  and `Registry`.
- `src/providers/`: built-in providers (`apps.rs`, `windows.rs`, `calc.rs`, `commands.rs`,
  `files.rs`, `settings.rs`, `projects.rs`), custom script provider (`script.rs`) and
  `build_registry` (`mod.rs`).
- `src/icons.rs`: background XDG icon resolver and rasterizer (`magick`/`convert`) for `.desktop`
  `Icon=` names and window classes, waking the view with `Cx::waker()`.
- `src/view.rs`: `g1::ui::View` rendering the Spotlight overlay with `g1::uic::ornate`, background
  search worker woken via `Cx::waker()`, full keyboard navigation and headless `Ui` tests.
- `src/main.rs`: `tess-shell` widget entry point (`tess_shell::run_with`, overlay layer with
  the keyboard until something else is clicked, which closes it), `--prefix <prefix>` and `--simulate [query]`. A persistent widget
  loops: `Switch` says whether it is open, so that a toggle closes or opens it, and
  `SpotlightView::reopened` keeps the registry and icons while it builds a new registry.

## Invariants

- Every search source implements `Provider` and registers in `Registry` without modifying any other
  provider.
- The window provider uses `tess_shell::windows` to restore minimized windows. Keep its
  activation in focus-only mode so selecting the active window leaves it visible.
- Never block the UI thread on filesystem walks or external scripts; queries run on the background
  worker thread and wake the view with `Cx::waker()`.
- Spawned apps, files, commands and terminals are detached (`Stdio::null()`) so closing Spotlight
  never kills what it launched.
- Apps start through [`tess_gpu::prepare`](../tess-gpu/SKILL.md), which puts them on their graphics
  card.
- The search input stays focused while navigating results with `Up`/`Down`, `Ctrl+N`/`Ctrl+P`,
  `Tab`, `Enter`, `Shift+Enter` and `Escape`.
- Moving the selection with the keyboard scrolls the list so the selected row stays in view
  (`reveal_selected`), and a new query scrolls back to the top.

Refresh `tess_shell::ThemeWatch` before drawing the widget. Leave the simulation theme under
keyboard control.

## Changing it

`cargo test -p tess-search` runs provider unit tests and headless `g1::ui::Ui` keyboard tests.
Preview the interface on any desktop with `cargo run -p tess-search -- --simulate` (supports
`--theme <name>`, `--light`/`--dark`, an optional initial query, and live theme switching with
`Ctrl+Left`/`Ctrl+Right` and `Ctrl+M`). Test `Alt+Space`,
Hyprland window switching and `tess-shell toggle search` inside the VM. On an installed system,
`tess fork search` builds a changed one.

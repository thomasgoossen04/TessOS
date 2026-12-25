# Spotlight search

`tess-search` is the desktop Spotlight search widget (`Alt+Space`). `tess-shell` toggles it as a
layer-shell overlay that has the keyboard (`tess-shell toggle search`).

Spotlight follows theme and icon changes while keeping the query and selection.

Once opened it stays running, so it opens again at once, with an empty query. What it found the last
time shows first and it looks again for apps, files and projects. `persistent = false` in its
`shell.conf` section ends it on every close.

## Keyboard shortcuts

| Key | Action |
|-----|--------|
| `Up` / `Down` or `Ctrl+P` / `Ctrl+N` or `Ctrl+K` / `Ctrl+J` | Move selection |
| `Enter` | Run the selected item (or copy calculator results) |
| `Shift+Enter` | Secondary action (run command in terminal, copy file path, open project folder shell) |
| `Tab` | Complete a `/prefix`, cycle AI CLI in the project picker, or move selection down |
| `Escape` | Close Spotlight, as clicking something else does |

## Query routing

- Typing text searches all enabled global providers and ranks matches across them.
- Typing `/` lists all active provider prefixes.
- Typing `/<prefix> <query>` narrows search to that provider.
- `=<expr>` targets the calculator; `><command>` targets shell commands.

## Built-in providers

| Id | Prefix / aliases | Global | What it does |
|----|------------------|--------|--------------|
| `apps` | `/apps` | Yes | Scans XDG `.desktop` applications and launches them |
| `windows` | `/win`, `/windows` | Yes | Lists open windows and restores a minimized selection to its original workspace |
| `calc` | `/calc`, `=` | Yes (expressions) | Evaluates arithmetic, powers, percentages, hex/bin and math functions; copies result |
| `settings` | `/settings`, `/set`, `/config` | Yes | Opens TessOS setup or edits TessOS config files in a terminal editor |
| `files` | `/files`, `/f` | Yes (2+ chars or path) | Walks configured user directories or browses paths starting with `/` or `~/` |
| `commands` | `/cmd`, `/run`, `>` | No | Completes `$PATH` executables and runs arbitrary shell commands |
| `projects` | `/projects`, `/p`, `/claude`, `/agy`, `/codex`, `/qwen` | No | Picks a project folder or preset and opens the chosen AI coding CLI in a terminal |

## Configuration (`~/.config/tessos/search.conf`)

`tess-search` writes a template `~/.config/tessos/search.conf` on first run. Providers can be
reordered, disabled, configured or added without recompiling:

```ini
[search]
providers = apps, windows, calc, settings, files, commands, projects
disabled =
max_results = 10
terminal = ghostty

[provider.projects]
roots = ~/Dev
presets = ~/Dev/dotfiles/claude/presets
clis = claude, agy, codex, qwen

[provider.notes]
label = Notes
prefix = notes
icon = file-text
global = false
freeform = true
command = ~/.config/tessos/search-notes.sh
exec = ghostty -e nvim {selection}
```

Custom script providers read `title<TAB>value` (or plain `title`) lines from `command` and run
`exec` with `{selection}`, `{value}` and `{query}` safely shell-quoted. Setting `freeform = true`
allows running `exec` on raw input when no candidate matches.

## Adding a Rust provider

Implement `tess_search::provider::Provider` in a new module under `crates/search/src/providers/`
and register it in `build_registry` (`crates/search/src/providers/mod.rs`). Existing providers do
not need to change.

## Previewing

Run `cargo run -p tess-search -- --simulate` to open Spotlight in a normal window without
`tess-shell` or Hyprland. Simulated mode shows a theme switcher bar at the top (`Ctrl+Left` /
`Ctrl+Right` cycles all 18 themes, `Ctrl+M` toggles light/dark), and accepts `--theme <name>`,
`--light` / `--dark`, and an optional initial query (e.g.
`cargo run -p tess-search -- --simulate --theme glass --light "6 * 7"`).

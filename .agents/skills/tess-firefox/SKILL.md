---
name: tess-firefox
description: The plugin that gives Firefox the desktop theme - an extension, its native messaging host and stylesheets for the profiles. Use when using or changing anything in crates/firefox or pkg/tess-firefox, or how Firefox looks.
---

# tess-firefox

What it does and why it has three parts: `docs/firefox/index.md`. It is a
[plugin](../tess-plugins/SKILL.md): the manifest and hooks are in `pkg/tess-firefox`.

## Modules

- `src/main.rs`: the command. `theme` writes the stylesheets, `off` removes them, and Firefox starts it
  with the manifest's path and the extension's id, which makes it the host.
- `src/theme.rs`: the theme in Firefox's terms. `colors` pairs each key of the theme API with the CSS
  variable Firefox puts it in, `message` is what the extension gets, and `chrome` and `content` are the
  stylesheets.
- `src/profiles.rs`: finds the profiles in `profiles.ini` and changes their `chrome` folder.
- `src/host.rs`: sends the message at the start and when `~/.config/tessos` changes.
- `files/extension/`: the extension. `files/tessos_theme.json`: the host's manifest.
  `files/tessos-firefox.js`: defaults for Firefox's settings.

## Invariants

- The name in `additional_backgrounds_size` (`tessos-<theme>-<mode>`) is what the stylesheet selects on.
  Firefox drops that value without a background image, hence the transparent one.
- Shapes are the same for every seed and palette. Colors in the shared rules come from variables that the
  extension sets (`accent`), or they wouldn't change while Firefox runs.
- Rules apply only in a window with our theme or with Firefox's default one (`STARTING`), so a theme
  the owner chose in Firefox stays whole.
- The host prints nothing but messages on stdout.
- The owner's `userChrome.css` and `userContent.css` lose nothing but our import.
- `extensions.startupScanScopes` is every scope: with only some, Firefox skips repairing its list of
  built-in extensions.

## Changing it

`cargo test -p tess-firefox` checks every theme, contrast included. To find a variable or a part's name,
unpack Firefox's own stylesheets into a scratch folder:

```sh
unzip -q /usr/lib/firefox/browser/omni.ja 'chrome/browser/skin/*'
unzip -q /usr/lib/firefox/omni.ja 'chrome/toolkit/skin/*'
```

`unzip` warns about the archive's layout and unpacks it anyway. Shapes are mostly design tokens
(`--border-radius-medium`, `--tab-border-radius`), set on `:root`.

Try a build with a Firefox profile and `HOME` of its own, never with the owner's. The packaged files
can lie over `/usr` and `/etc` in `bwrap` with `--overlay-src` and `--tmp-overlay`, which changes
nothing on the computer. `firefox --headless --marionette` with `MOZ_REMOTE_ALLOW_SYSTEM_ACCESS=1` lets
a script read the computed styles of the window. Raise the crate's version with every change: the
extension has the same one.

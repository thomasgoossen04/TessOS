---
name: new-app
description: How to start a new TessOS app (a crate in crates/) - naming, manifest, workspace wiring, the skill and docs it comes with, and its package - and how interface text is wrapped for translation. Use when a task needs a new crate or adds interface text.
---

# Starting a new app

## Interface text

Everything a person reads in an interface is wrapped so it can be
[translated](../../../docs/translations/index.md), in new and existing apps alike:

- `tr!("Save")`, `tr!("Open {name}", name = name)`, `trn!(count, "{n} file", "{n} files")`, and
  `tr!(in "context", "Open")` where one English word needs two translations. The text is a literal.
  Don't build a sentence out of translated pieces.
- The path that opens a window calls `tess_ui::i18n::init()` before it makes any text. Commands and
  services don't, so what they print stays English.
- A window title that a Hyprland rule matches (`crates/installer/files/hyprland.lua`, a package's
  `hyprland.lua`) stays English.
- Translate when drawing, not once: set a text field's `placeholder` in `render`, and keep no
  translated text in constants or long-lived state.
- Plain buttons and checkboxes keep the id g1 takes from their label. Give a fixed `.id(..)`
  where code or a test looks the id up, or would build it from a label; in a list it includes the
  item's key.
- Never translate what is parsed, compared, stored, logged or sent to a model.
- Run `cargo xtask translations` after changing text, and commit `translations/en.json` with it.

An app is one crate, `crates/<app>/`, named `tess-<app>` (binary `tess-<app>`). Check with the human
before adding one that `PLAN.md` or `docs/architecture.md` doesn't already name.

1. **Manifest**: `crates/<app>/Cargo.toml` with `name = "tess-<app>"`, `version = "0.1.0"`, a
   one-line `description`, and `edition`, `rust-version`, `license` and `publish` from the workspace
   (`.workspace = true`), plus `[lints] workspace = true`. Dependencies only as
   `{ workspace = true }`.
2. **Workspace**: add `"crates/<app>"` to `members` in the root `Cargo.toml`. g1 is already
   in `[workspace.dependencies]`.
3. **Code**: `src/main.rs` with a `//!` overview; split logic that can be tested without touching a
   system into modules with unit tests (see `build-and-test`).
   A program with a window sets `LinuxOptions::app_id` to `tess-<app>`, the name of its `.desktop`
   file, or the window switcher and the dock can't tell it from other apps. It has an icon of its own
   in `crates/<app>/files/tess-<app>.svg` (see `docs/branding.md`).
4. **Skill**: `.agents/skills/tess-<app>/SKILL.md` (see `writing-docs`), and a row for it in the
   skills table of `AGENTS.md` if the general row isn't enough.
5. **Docs**: `docs/<app>/index.md`, and a line for it in `docs/index.md`.
6. **Package**: `pkg/tess-<app>/PKGBUILD`, after the one in `pkg/tess-installer/`, a row in
   `docs/packages/index.md`, and its name in the package list of whatever installs it
   (`iso/packages.x86_64`, or `PACKAGES` in `crates/installer/src/plan.rs`).
7. The checks for the new crate pass (see `build-and-test`), with `cargo xtask skills` and
   `cargo xtask deps`. Commit.

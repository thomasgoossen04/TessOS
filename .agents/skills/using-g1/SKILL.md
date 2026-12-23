---
name: using-g1
description: How TessOS uses goosestack-1 (g1) for all Rust code - where it lives, how to depend on it, the house style it brings, and what to do when g1 lacks something. Read before writing Rust here.
---

# Using g1

All Rust in TessOS is built on g1 (goosestack-1), at `vendor/g1`.

- **On the development machine** `vendor/g1` is a symlink to `../../g1`, the checkout beside this one
  (`~/Dev/g1`), so a worktree of TessOS uses the g1 beside it. The workspace depends on
  the umbrella crate by path: `g1 = { path = "vendor/g1/crates/g1" }` in `[workspace.dependencies]`,
  and each app takes it as `g1 = { workspace = true, features = [...] }`.
- **Elsewhere** g1 comes from its public mirror, <https://github.com/thomasgoossen04/g1>.
- **In the ISO and on an installed system** g1's source ships next to TessOS's own, at the same
  relative path, so the apps rebuild there unchanged (see `docs/architecture.md`).
- **Look g1 up with `cargo g1`**, run from the root of this repo, instead of opening its files. Run
  `cargo g1 skill` once at the start of a session; it lists the blocks and explains the commands
  (`cargo g1 docs ui::TextField`, `cargo g1 search <words>`, `cargo g1 example ..`). Before using a
  block, read `cargo g1 docs <block>` and `cargo g1 skill <block>`. The themes are g1-uic's
  (`vendor/g1/crates/uic/themes.json`).
- **Never edit anything under `vendor/g1`.** g1 is developed separately, by the human or another
  agent.

## Style

Follow g1's style (`cargo g1 skill writing-g1`): plain data with public fields and
`Default`, no builders or typestate, owned values and handles instead of lifetimes, one small error
enum per crate, threads/jobs/channels and no async, no `syn`/`quote`/`proc-macro2`.

## Themed interfaces

TessOS apps build their interface inside `g1::uic::ornate(..)`. g1-uic keeps a theme's decorations
(backgrounds, window buttons, title bars, title and button styling) off unless a call asks for them,
and without them the themes are mostly recolorings.

Some of these decorations draw a window, and only something that stands for a window may have them.
Inside `ornate`, `card_header` has window buttons in Glass and a title bar in Classic, which look like
controls and do nothing:

- **A card inside a window** (a form, a section, a list entry) gets `tess_ui::section_header`, which
  leaves those out. An app in an ordinary window has no other cards, since the compositor draws its
  title bar.
- **The outermost panel of a full-screen app**, such as the installer, setup or the login screen,
  stands for a window and gets `card_header`.

Give panels of your own `surface_fill` and `surface_blur`, so a theme's material reaches them.
Draw icons as `UiIcon` with `ui_icon`, `ui_icon_muted`, `ui_icon_styled`, `ui_icon_button` or
`sidebar_item_ui_icon`, never `LucideIcon`, so they follow the owner's icon set, and set the theme each frame with `tess_ui::use_theme`.

Password inputs are `TextField::default().with_secret()` drawn with `text_field`; a "Show" button
switches the field's `secret`.

## When g1 is missing something

1. Try `cargo g1 search` with other words. It may exist under another name.
2. If it is general-purpose (anyone building apps would want it), add it to `docs/g1-wishlist.md`
   with what TessOS needs it for. Move the item that needs it to Blocked in `PLAN.md`, or keep going
   with a small, clearly temporary version inside TessOS if the human agrees.
3. If it is specific to TessOS, write it in a TessOS crate.
4. An external crate needs the human's approval first (see `adding-a-dependency`).

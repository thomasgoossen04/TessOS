---
name: using-g1
description: How TessOS uses goosestack-1 (g1) for all Rust code - where it lives, how to depend on it, the house style it brings, what to do when g1 lacks something, and which changes to g1 agents make themselves and which need permission. Read before writing Rust here and before changing anything in g1/.
---

# Using g1

All Rust in TessOS is built on g1 (goosestack-1), in `g1/`.

- **Depend on it** through the umbrella crate: `g1 = { path = "g1/crates/g1" }` in
  `[workspace.dependencies]`, and each app takes it as `g1 = { workspace = true, features = [...] }`.
- **It is a Cargo workspace of its own**, with its own lockfile, `deps.allow`, `xtask`, docs and skills.
  It ships with TessOS's source, so the apps rebuild on an installed system unchanged (see
  `docs/architecture.md`).
- **Look g1 up with `cargo g1`**, run from the root of this repo, instead of opening its files. Run
  `cargo g1 skill` once at the start of a session; it lists the blocks and explains the commands
  (`cargo g1 docs ui::TextField`, `cargo g1 search <words>`, `cargo g1 example ..`). Before using a
  block, read `cargo g1 docs <block>` and `cargo g1 skill <block>`. The themes are g1-uic's
  (`g1/crates/uic/themes.json`).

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

Call `app_shell` outside `ornate`, with its parts drawn inside: within it, Glass paints a backdrop over
the desktop that shows through the window.

Give panels of your own `surface_fill` and `surface_blur`, so a theme's material reaches them.
Draw icons as `UiIcon` with `ui_icon`, `ui_icon_muted`, `ui_icon_styled`, `ui_icon_button` or
`sidebar_item_ui_icon`, never `LucideIcon`, so they follow the owner's icon set, and set the theme each frame with `tess_ui::use_theme`.

A program that starts itself again uses `g1::current_exe()`: std's path is wrong once an update has
replaced the program while it runs.

Password inputs are `TextField::default().with_secret()` drawn with `text_field`; a "Show" button
switches the field's `secret`.

## When g1 is missing something

1. Try `cargo g1 search` with other words. It may exist under another name.
2. If it is specific to TessOS, write it in a TessOS crate.
3. If it is general-purpose (anyone building apps would want it) and small, add it to g1 as part of
   your task.
4. If it is general-purpose and larger, ask the human. Until they agree, it goes in
   `docs/g1-wishlist.md` with what TessOS needs it for, and the item that needs it moves to Blocked in
   `PLAN.md`.
5. An external crate always needs the human's approval first (see `adding-a-dependency`).

Don't work around a gap or bug in g1 inside an app when a small change to g1 solves it.

## Changing g1

**Small changes are yours to make**, without asking:

- fixing a bug, a wrong doc or a misleading skill;
- adding a field, variant, method or small function to an existing block, when code that uses the
  block keeps compiling and behaving the same;
- making something faster or simpler inside a block without changing what it does.

**Larger changes need the human's permission first**:

- a new block, a new feature of the umbrella crate, or a new area in an existing block (such as drag
  and drop in `g1-ui`);
- breaking or redesigning a public API, or changing behaviour that other code relies on;
- rewriting a block's internals, its on-disk format or a platform backend;
- a new external crate;
- changing g1's rules: its `AGENTS.md` or the skills on how it is written.

When you ask, say what the API would look like, which blocks and platforms it touches and what the
alternative inside TessOS is. A task in which the human names the g1 change is the permission for it.
When you can't tell which side a change is on, ask.

g1's principles hold for every change, however small:

- **Read `g1/AGENTS.md` and follow it** for anything under `g1/`, starting with
  `cargo g1 skill writing-g1` and the block's own skill. Where its rules and TessOS's differ, g1's
  win inside `g1/`.
- **g1 knows nothing of TessOS.** No TessOS names, paths or assumptions in its code, docs or examples.
  An addition has to make sense to someone who has never heard of TessOS.
- **It works on Linux, macOS and Windows**, although TessOS is Linux only.
- The block's version and the umbrella `g1`'s are bumped (`cargo g1 skill versioning`), and its docs,
  skill and example change in the same commit.
- A small change gets the checks of the blocks it touches, a large one the full check, which at the
  root includes g1's (see `build-and-test`).
- Commit the g1 change on its own, before the TessOS change that uses it.

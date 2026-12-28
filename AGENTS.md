# TessOS

TessOS is an Arch-based Linux distribution that is minimal by default and customized through AI.
The installer sets up the basics, then an AI setup session builds the system the owner needs: the
packages, the configs, one of 18 themes and the Hyprland layouts (floating, tiling, scrolling). After
setup the same AI tweaks and fixes the system, and it can change the source of TessOS's own apps,
which ship with the system and are rebuilt on it. Every change sits on a btrfs snapshot that can be
booted and rolled back to.

- `PLAN.md`: the rolling queue of work. Take the top item unless the human names another.
- `docs/`: how TessOS works and why, an `index.md` in every folder. `docs/architecture.md` holds the
  design and every decision made so far. `docs/g1-wishlist.md`: larger g1 changes TessOS wants.
- `crates/<app>/` (`tess-<app>`): the TessOS apps, all Rust on g1.
- `g1/`: goosestack-1, the general-purpose Rust building blocks all code here uses. A workspace of its
  own with its own rules (`g1/AGENTS.md`), docs and skills. Look it up with `cargo g1` instead of
  opening its files: run `cargo g1 skill` before the first Rust of a session; see `using-g1`.
- `xtask/`: the repo's tooling (`cargo xtask check`), plain Rust with no dependencies.
- `deps.allow`: external crates TessOS itself adds, each with a reason (g1's own are allowed through
  `g1/deps.allow`).
- `.agents/skills/`: the skills below, plus one per app (`tess-<app>/`). `CLAUDE.md` and `.claude`
  are symlinks to `AGENTS.md` and `.agents`; Codex and Antigravity read `AGENTS.md` and
  `.agents/skills/` directly. Edit the originals only.

## Hard rules

1. **Never push.** Don't run `git push` in any form, and never use `--no-verify` to get around the
   hook. Pushing is for the human. Commit on your own; see `git-workflow`.
2. **Rust on g1.** The one exception is the Hyprland plugin for title bars, which must be C++ and
   only draws and handles the bars. No async. If g1 lacks something general-purpose or has a bug,
   change g1 instead of writing a workaround: small changes on your own, larger ones only with the
   human's permission, and always by g1's own rules. `using-g1` says which is which.
3. **No new external crate without the human's approval.** See `adding-a-dependency`.
4. **Keep `PLAN.md` current in the same commit as the work.** Remove what's finished, add what's
   newly planned; see `planning`.
5. **Start each task by bumping the versions of the crates it changes** and committing that bump;
   see `versioning`.
6. **Docs and comments describe what is, never current state** (no "not yet", "TODO", "planned").
   Plans go in `PLAN.md`. See `writing-docs`.
7. **Every app has a skill, and it stays current.** The skills ship with the source, so the AI on an
   installed TessOS can change the apps too. See `new-app` and `writing-docs`.
8. **The host is not the test machine.** Never install packages, change system config, or run the
   installer on the development host; everything distro-level runs in the VM. See `build-and-test`.
9. **Never take screenshots.** For visual work, tell the human what to run and what they should see.
10. **The checks that fit the change pass before every commit.** The full `cargo xtask check` is heavy and
    only for large edits, mainly to g1. See `build-and-test`.
11. **Hand unrelated problems to another agent.** See `delegating-fixes`.

## Skills: read the one that matches the task

| Task | Skill |
|------|-------|
| Picking up, finishing or adding work | `.agents/skills/planning/SKILL.md` |
| Writing Rust, needing something g1 doesn't have, or changing g1 | `.agents/skills/using-g1/SKILL.md` |
| Starting a new app (crate); adding or changing interface text | `.agents/skills/new-app/SKILL.md` |
| Building, testing, the ISO and the VM | `.agents/skills/build-and-test/SKILL.md` |
| Writing docs, README, skills or comments | `.agents/skills/writing-docs/SKILL.md` |
| Starting any task that changes a crate; version numbers | `.agents/skills/versioning/SKILL.md` |
| Needing a crate from crates.io | `.agents/skills/adding-a-dependency/SKILL.md` |
| Finding a problem unrelated to your task | `.agents/skills/delegating-fixes/SKILL.md` |
| Committing; git commands that are off limits | `.agents/skills/git-workflow/SKILL.md` |
| Using or changing an app | `.agents/skills/tess-<app>/SKILL.md` |

## Keep the rules in one place

The skills are the source of truth for how work is done here. When a decision changes a convention,
update the skill in the same commit. Don't copy rules into other files; link to the skill.

## Before you finish

- Delete scratch files your commands left behind; run probes in a temp directory, not in the repo.
- The skill and docs of every app you changed describe it as it now is.
- The checks that fit your change pass and your work is committed. Tell the human what you committed; they
  push.

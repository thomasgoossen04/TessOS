# g1

g1 (goosestack-1) is a set of building blocks for Rust that fixes two problems: **slow compile
times** and **complicated code**. Every block keeps its dependency tree minimal and its API small and
plain, and works on Linux, macOS and Windows without platform-specific code from the user.

g1 lives in the TessOS repository, whose apps are built on it, and knows nothing of TessOS: no TessOS
names, paths or assumptions in its code, docs or examples. It is a workspace of its own; run the
commands below, and read the paths, from `g1/`. The rules here hold for everything under `g1/`, and
win over TessOS's (`../AGENTS.md`) where they differ.

- `crates/g1/`: the umbrella crate users depend on. By default it is only `g1-core`, re-exported at
  the root; every other block is an optional feature exposed as a module (`g1::gpu`, ...).
- `crates/core/` (`g1-core`): the foundation: things that make everyday Rust easier and faster
  (`parallel_for!`, jobs, arenas, handles, ...). It depends on nothing outside std; its proc macros
  are in `crates/core-macros/` (`g1-core-macros`). Other blocks build on it.
- `crates/<block>/` (`g1-<block>`): one building block each; `crates/<block>-macros/` holds its
  proc macros when it needs any.
- `docs/`: how each block works and why, one folder per crate, an `index.md` in every folder. Read
  the relevant folder before changing a block.
- `examples/`: small runnable Cargo projects (`examples/<block>/`) showcasing each block through the
  umbrella `g1` crate, each with a `README.md`.
- `tool/` (`g1-tool`): the `g1` command, which looks up g1's API, guides, examples and source for
  agents; `cargo g1` here and at the root of the repository.
- `xtask/`: g1's tooling (`cargo xtask check`), plain Rust with no dependencies.
- `deps.allow`: the only external crates allowed anywhere in the dependency tree, each with a reason.
- `.agents/skills/`: the skills below, plus one per building block (`g1-<block>/`) on how to use and
  change it. `.claude/skills` and `CLAUDE.md` are symlinks to these files;
  Codex and Antigravity read `AGENTS.md` and `.agents/skills/` directly. Edit the originals only.

## Look things up with `cargo g1`

Don't read whole source files, guides or examples to find something out: ask for the part you need.
Run `cargo g1 skill` once at the start of a session; it lists the blocks and explains the commands.

- `cargo g1 search <words>`: find the item, guide or skill for something.
- `cargo g1 docs ui`, `cargo g1 docs ui::TextField`, `cargo g1 docs ui/controls`: a block, item or guide.
- `cargo g1 example ui::TextField`: code that uses an item.
- `cargo g1 src ui::controls`, `cargo g1 src ui::TextField::new`: a module's outline with line
  numbers, or the source of one item, private ones included.

Open a file only to edit it, at the lines `cargo g1 src` gave.

## Hard rules

1. **Never push.** Don't run `git push` in any form (and never use `--no-verify` to get around the hook).
   Pushing is for the human who drives the session. Commit on your own; see
   `../.agents/skills/git-workflow/SKILL.md`.
2. **No new external dependency without the human's approval.** Propose it with the numbers from
   `adding-a-dependency`, then wait. `cargo xtask deps` rejects any crate missing from `deps.allow`.
3. **No `syn`, `quote` or `proc-macro2`.** Proc macros parse `proc_macro::TokenStream` by hand;
   see `writing-macros`.
4. **One API on every platform.** `#[cfg(target_os = ...)]` only inside a crate's `sys/` module.
   Platform-specific control goes through optional fields in options structs.
5. **No async.** Use threads, jobs and channels.
6. **Start each task by bumping the versions of the crates it changes** and committing that bump.
   Every crate has its own version; patch unless the human says otherwise. See `versioning`.
7. **Docs and comments describe what is, never current state** (no "not yet", "TODO", "planned").
   Comments are minimal; explanations go in the `docs/` tree. See `writing-docs`.
8. **Never take screenshots.** For visual work, ask the human to verify it at the end of the task,
   with what to run and what they should see. See `build-and-test`.
9. **The checks that fit the change pass before every commit.** The full `cargo xtask check` is heavy and
   only for large edits. See `build-and-test`.
10. **Every building block has a skill, and it stays current.** A new crate `g1-<block>` comes with
    `.agents/skills/g1-<block>/SKILL.md`; a change to a block's API, behaviour or internals updates
    that skill in the same commit. See `writing-docs`.
11. **Every building block has an example, and it stays current.** Add a runnable project with a
    `README.md` in `examples/<block>/` for each block, and update it when the block's API changes.
    See `writing-examples`.
12. **Hand unrelated problems to another agent.** A failure or bug that your task didn't cause and
    doesn't cover goes to a second, cheaper agent, started without asking; see
    `../.agents/skills/delegating-fixes/SKILL.md`.
13. **Larger changes need the human's permission.** Fixes and small additions don't. "Changing g1" in
    `../.agents/skills/using-g1/SKILL.md` says which is which.

## Skills: read the one that matches the task

| Task | Skill |
|------|-------|
| Writing or reviewing any code in g1 | `.agents/skills/writing-g1/SKILL.md` |
| Writing docs, README, doc comments or code comments | `.agents/skills/writing-docs/SKILL.md` |
| Writing or updating a runnable example in `examples/` | `.agents/skills/writing-examples/SKILL.md` |
| Building, testing, checking other platforms, measuring compile time | `.agents/skills/build-and-test/SKILL.md` |
| Starting a new building block (crate) | `.agents/skills/new-building-block/SKILL.md` |
| Writing a `macro_rules!` or proc macro | `.agents/skills/writing-macros/SKILL.md` |
| Needing a crate from crates.io | `.agents/skills/adding-a-dependency/SKILL.md` |
| Starting any task that changes a crate; version numbers | `.agents/skills/versioning/SKILL.md` |
| Finding a problem unrelated to your task | `../.agents/skills/delegating-fixes/SKILL.md` |
| Committing, branches, what git commands are off limits | `../.agents/skills/git-workflow/SKILL.md` |
| Using or changing a building block | `.agents/skills/g1-<block>/SKILL.md` (e.g. `g1-core`) |

## Keep the rules in one place

The skills are the source of truth for how code here is written. When a decision changes a convention
(a new rule, a changed pattern, a new block in `g1-core` that replaces hand-written code), update the
skill in the same commit. Don't copy rules into other files; link to the skill instead.

## Before you finish

- Search g1 (`cargo g1 search`) before writing a helper; if a helper is broadly useful, it belongs there.
- Delete scratch files your commands left behind; run probes in a temp directory, not in the repo.
- The skill of every block you changed describes it as it now is.
- The checks that fit your change pass and your work is committed. Tell the human what you committed; they push.

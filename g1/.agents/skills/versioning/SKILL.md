---
name: versioning
description: How versions work in g1 - every crate has its own semver version, a session starts by bumping the crates it will change (patch unless the human says otherwise) and committing that bump, when to raise a change with the human, 0.x until a block is done, then 1.0.0. Use at the start of every task that changes a crate, and whenever a change seems bigger than its bump.
---

# Versioning

Every crate has its own [semver](https://semver.org) version in its `Cargo.toml`. There is no
workspace-wide version. `xtask` is tooling, not a building block, and is never versioned.

## The human chooses the level

When the human gives you a task, they have already judged what kind of version it is:

- The task says nothing about the version: it is a **patch**.
- The task says "minor" or "major" (or "breaking", "new feature"): bump that level.

## Bump first, then work

1. Before you change any code, work out which crates the task changes.
2. Bump each of them at the level the human chose, using the rules below. Bump the umbrella `g1` at
   the same level when a block it re-exports is bumped, since `g1` users see that change too.
3. Commit only the bump: `<crate>: bump to <version>` (one commit for all bumped crates is fine:
   `repo: bump g1-core to 0.1.3, g1 to 0.1.5`).
4. Then do the work.

If, during the task, you have to change a crate you didn't bump, bump it at the same level and
commit that bump before committing the change.

Bump once per session. If the human gives you several tasks in one session, the bump at the start
covers all of them, unless a later task names a higher level: then raise the bump for that task
(`0.1.3` → `0.2.0`) and commit it.

| Level | From `1.2.3` | From `0.4.2` |
|-------|--------------|--------------|
| patch | `1.2.4` | `0.4.3` |
| minor | `1.3.0` | `0.5.0` |
| major | `2.0.0` | ask the human (it usually means "this block is done": `1.0.0`) |

Bumping a level resets the levels below it to 0.

## When the bump doesn't fit the change

Semver says: **patch** for fixes and internal changes, **minor** for new backwards-compatible API,
**major** for breaking changes. Stop and raise it with the human when the work clearly needs a higher
level than the one you were given, above all when it **breaks** an existing public API of a mature
block. Don't silently pick another level, and don't quietly shrink the work to fit the bump.

How strictly to apply this depends on how mature a block is:

- **A young block (`0.x`)** is still being built. A "patch" that adds a lot is normal here because
  things don't exist yet. Accept it and keep going; mention a large addition in your report at most.
- **A mature block (`1.0.0` and up)** has users who rely on semver. Any breaking change, and any
  sizable new API under a patch, is something to raise before you do it.

## New crates and 1.0.0

- A new crate starts at `0.1.0`; the session that creates it doesn't bump it again.
- It stays `0.x.y` while it is being built. When the block is done (its API is complete and
  settled), it goes to `1.0.0`. The human decides that; you may suggest it when a task finishes the
  last planned piece.
- The umbrella `g1` follows the same rule and will stay `0.x` until the framework as a whole is done.

## The check

`cargo xtask versions` reports a crate whose `src/` or `Cargo.toml` changed since the last push
(`@{upstream}`) while its version did not. It can't know which level the human chose: that part is
up to you.

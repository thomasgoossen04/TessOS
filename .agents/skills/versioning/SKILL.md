---
name: versioning
description: How versions work in TessOS - every app crate has its own semver version that its package uses, a session starts by bumping the crates it will change (patch unless the human says otherwise) and committing that bump, 0.x until an app is done. Use at the start of every task that changes a crate.
---

# Versioning

Every crate has its own [semver](https://semver.org) version in its `Cargo.toml`, and its Arch
package's `pkgver` is that version. There is no workspace-wide version. `xtask` is tooling and is
never versioned. The version is how an installed TessOS tells upstream releases apart from local
AI edits, so it matters even while the owner is the only user.

## The human chooses the level

- The task says nothing about the version: it is a **patch**.
- The task says "minor" or "major" (or "breaking", "new feature"): bump that level.

## Bump first, then work

1. Before you change any code, work out which crates the task changes.
2. Bump each of them at the chosen level.
3. Commit only the bump: `<area>: bump to <version>` (one commit for several crates is fine:
   `repo: bump tess-installer to 0.1.3, tess-agent to 0.2.1`).
4. Then do the work. If you have to change a crate you didn't bump, bump it and commit that first.

Bump once per session; a later task that names a higher level raises the bump.

| Level | From `1.2.3` | From `0.4.2` |
|-------|--------------|--------------|
| patch | `1.2.4` | `0.4.3` |
| minor | `1.3.0` | `0.5.0` |
| major | `2.0.0` | ask the human (it usually means "this app is done": `1.0.0`) |

g1's crates follow the same levels, and a bumped block bumps the umbrella `g1` too: see
`cargo g1 skill versioning`.

A new crate starts at `0.1.0`; the session that creates it doesn't bump it again. When the work
clearly needs a higher level than you were given, raise it with the human instead of picking one.

## The check

`cargo xtask versions` reports a crate whose `src/` or `Cargo.toml` changed since the last push
(`@{upstream}`) while its version did not. The level is up to you.

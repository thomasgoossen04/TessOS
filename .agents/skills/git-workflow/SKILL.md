---
name: git-workflow
description: How agents use git in TessOS - commit on your own in small steps on the current branch after the related checks pass, message format, and the commands that are off limits (push, history rewrites, --no-verify). Use before committing or running any git command that changes history or remotes.
---

# Git workflow

Commit without asking. Never **push**: the human reviews and pushes. The remote is GitHub
(`git@github.com:thomasgoossen04/TessOS.git`).

## Committing

- Commit on the **current branch** (usually `main`). Don't create branches unless the human asks.
  Agents that fix unrelated problems work in detached worktrees (see `delegating-fixes`).
- The first commit of a task that changes a crate is the version bump (see `versioning`).
- Commit after each finished, logical step. Many small commits are better than one large one. Don't
  commit work that is half done.
- Run the checks that fit the change first (see `build-and-test`). Never commit when one fails. If something unrelated was already broken,
  say so instead of committing over it.
- `PLAN.md` changes go in the same commit as the work (see `planning`).
- Stage explicitly (`git add <paths>`) and look at `git status` and `git diff --staged` first, so no
  build output, ISOs, VM disks (`*.qcow2`, `*.img`), archiso work folders or secrets slip in.
- Don't commit or discard the human's own uncommitted changes.

## Messages

```
installer: create the btrfs subvolume layout for snapper

Optional body: why the change was made and anything a reviewer should know,
wrapped at 72 columns.

Co-Authored-By: <your agent's attribution line, if your tool defines one>
```

Subject: `<area>: <what it does>`, imperative, lower case after the colon, at most ~72 characters,
no trailing period. The area is the crate without its `tess-` prefix (`installer`, `agent`,
`settings`), the full name for a g1 crate (`g1-ui`, or `g1` for all of it), or `iso`, `pkg`,
`xtask`, `plan`, `docs`, `skills`, `repo`.

## Off limits

- `git push` in any form, or pushing by other means. Never bypass the hook with `--no-verify`.
- Rewriting commits you didn't make in this session (`rebase`, `reset`, `--amend`, force anything).
- Destroying work (`reset --hard`, `checkout -- .`, `clean -f`, `stash drop`, deleting branches)
  when it isn't yours or you aren't sure. Ask instead.
- Changing git config, remotes or hooks (`core.hooksPath` must stay `.githooks`).

## Ending a task

Leave the working tree clean (or with only the human's own changes) and list the commits you made.

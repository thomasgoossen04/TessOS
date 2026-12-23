---
name: delegating-fixes
description: What to do when work turns up a problem unrelated to the current task (a failing test, a validation error, a bug in another app) - hand it to a second, cheaper agent in its own git worktree, which model to pick, trying the local Qwen first. Use as soon as you find such a problem, instead of fixing or ignoring it.
---

# Delegating unrelated fixes

A problem in TessOS that your task didn't cause and doesn't cover goes to another agent. Start it
without asking, tell the human that you did, and carry on with your own work.

- A problem your own change caused, or that is part of your task, is yours to fix.
- A problem in g1 is not fixed from here: report it to the human (see `using-g1`).
- A problem that exists only with uncommitted changes you didn't make belongs to whoever is making
  them: report it to the human.
- One fixer per problem. **A fixer never starts another agent**: it fixes what it was given and
  reports anything else.

## Give it a worktree

The fixer works on a copy of `HEAD`, so it can't disturb the files you are editing:

```sh
dir=$(mktemp -d)/fix
git worktree add --detach "$dir" HEAD
ln -s "$(realpath vendor/g1)" "$(dirname "$dir")/g1"
```

`vendor/g1` is a relative link, so a worktree finds g1 beside itself.

Its prompt has everything it needs, since it starts with no context: the directory, the command that
shows the failure and its output, and these instructions: work only in that directory, follow
`AGENTS.md` (including the version bump), commit, don't push, don't start other agents.

## Judge how hard it is

Guess from what you have already seen, without investigating further, and give the fixer that much
thinking. More thinking than a fix needs only makes it slower. When in doubt between two, take the
lower one.

| The problem | Qwen `--thinking` | Paid fixer's effort |
|-------------|-------------------|---------------------|
| Easy: the error points at the cause (a type error, a lint, one wrong line) | `minimal` | low |
| Moderate: the cause has to be traced through a few files | `medium` | medium |
| Hard: intermittent, concurrency, memory safety, `unsafe`, boot, disk or package internals | `high` | high |

## Pick the agent

### 1. The local Qwen, when it is running

It costs nothing, so it gets the first try. It is running only if this prints exactly `running`:

```sh
~/.config/umbriel/strata-qwen.sh status
```

Any other output, or no such script, means skip to step 2. Never start, stop or switch the model.

```sh
cd "$dir" && AI_AGENT=pi timeout 30m qwen -p --session-dir "$dir.session" --thinking <level> "<prompt>" </dev/null
```

It prints only when it finishes. To see what it is doing before then, read the transcript in
`$dir.session/`.

Keep `AI_AGENT=pi`: the `pre-push` hook recognizes agents by their environment. Qwen runs without
approval prompts, so if your tool refuses to start it, don't work around that; go to step 2.

It has failed if it exits with an error or times out, commits nothing, or its commits don't hold up:
read the diff and run `cargo xtask check` in the worktree yourself. A weakened or deleted test is a
failure too. Remove the worktree, make a fresh one and go to step 2.

### 2. A paid model, one tier down

Use your tool's subagent with a model override, or its CLI in non-interactive mode with a model flag,
and set the effort from the table above where the tool allows it. If Qwen failed, go one level up.

| You are | The fixer is |
|---------|--------------|
| Claude Opus or Fable | Sonnet |
| Claude Sonnet | Sonnet |
| Gemini Neon | Hydrogen |
| Gemini Hydrogen | Hydrogen |
| GPT Astra | Sol |
| GPT Sol | Sol |
| anything else | your own model |

Never use a small fast model (Haiku, Flash, Luna and the like): a bad fix costs more than it saves.

## Bring the fix back

Review the diff, and check the version bump yourself: `cargo xtask check` skips its version check in a
detached worktree. Every crate whose `src/` or `Cargo.toml` the fix changes needs one (see
`versioning`). Then, from the repository:

```sh
git cherry-pick <commits>
git worktree remove "$dir"
rm -rf "$dir.session"
```

If a version line in `Cargo.toml` or `Cargo.lock` conflicts, keep the higher version. If git refuses
because the fix touches files with uncommitted changes, or the conflict is in code, run
`git cherry-pick --abort` if one is in progress, keep the worktree and give the human the commit
hashes and the directory.

If the paid fixer fails too, remove its worktree and report the problem to the human.

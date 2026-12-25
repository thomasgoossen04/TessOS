---
name: tess-code-executor
description: The Code app's program on other devices (Linux, macOS, Windows) - runs commands and coding agents there over SSH, with work moved by git. Use when using or changing anything in crates/code-executor, or how tess-code reaches a device.
---

# tess-code-executor

What it does and why: `docs/code-executor/index.md`. The app's side is in `crates/code` (skill
`tess-code`).

## Where things are

| File | What |
|------|------|
| `src/protocol.rs` | The messages, and `PROTOCOL` |
| `src/daemon.rs` | `serve`: repositories, worktrees, commands, sessions |
| `src/session.rs` | A program on a pseudoterminal, and what it showed |
| `src/transfer.rs` | Snapshots, packs and mirrors, used on both sides |
| `src/install.rs` | The service of each system, `authorized_keys`, `connect` |
| `src/mcp.rs` | The tools of agents, which `tess-code mcp` serves too |

## Rules

- Raise `PROTOCOL` with every change to a message: fields go by position. `Request::Hello` stays as it
  is, or versions that differ can't tell each other.
- Names from the other side become paths and refs only after `is_name`, `is_id` or `transfer::set`.
- `mcp::FREE` lists the tools that need no permission. One that runs commands or scripts, or writes files of the
  project, never belongs there.
- `authorized_keys` belongs to the owner: change only the line that ends in `tess-code:CLIENT`.
- A command for Windows goes through cmd or PowerShell, whichever the owner's shell is: no quotes inside
  `cmd /d /c "…"`, and paths from the owner's folder, whose name can have spaces.
- The crate builds on Linux, macOS and Windows, and only with g1.
- Whoever opens a call finishes its side after its last message; dropping a call that is open on either
  side cancels it.

## Changing it

`cargo test -p tess-code-executor` runs the executor in a temporary folder, without SSH or a service.
For the other systems:

```sh
cargo check -p tess-code-executor --target x86_64-pc-windows-msvc
cargo check -p tess-code-executor --target aarch64-apple-darwin
```

A device gets a changed executor with **Update** under Settings, Devices, or `tess-code update-device NAME`.

With a device that is set up, two tests run on it for real, the first any command and the second Claude
Code, which gets no prompt. `HOME=DIR tess-code add-device NAME ADDRESS` sets one up apart from the app's own,
in `DIR/.local/share/tessos/code/devices/NAME`:

```sh
export TESS_CODE_DEVICE=DIR/.local/share/tessos/code/devices/NAME
TESS_CODE_TRY='cd g1 && cargo test' cargo test -p tess-code a_real_device -- --ignored --nocapture
cargo test -p tess-code a_real_agent -- --ignored --nocapture
```

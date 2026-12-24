# tess-code-executor

The part of [the Code app](../code/index.md) that runs on the owner's other computers. It runs commands
there on a copy of an agent's files, and whole agents, so that work can be done and tested on the
system and hardware it is for. It works on Linux, macOS and Windows and needs only git there.

## How it is reached

```
Code app ── ssh, with a key only for this ──> tess-code-executor connect ── socket ──> tess-code-executor serve
```

Everything goes through the device's own SSH server. The executor opens no port and has no
cryptography of its own. SSH checks the identity of both sides: the device by its host key, which has
to be in the owner's `known_hosts`, and the app by a key made for that one device.

That key can't open a shell. Its line in `authorized_keys` starts `connect` whatever is asked for, and
`restrict` turns off forwarding and terminals. Adding a device tests this, and removes the key again if
another command ran.

On Windows the owner's shell for SSH can be cmd or PowerShell. Whatever is sent there is one call of
`cmd` that starts in the owner's folder and has no quotes inside, because the two read those differently.

`connect` only passes bytes on to `serve`, which runs in the owner's session on the device. It has to
be there because a program that an SSH server starts on Windows has no desktop and no graphics card, and
because work goes on when the connection breaks. `serve` accepts only processes of its own user.

| System | What starts `serve` |
|--------|---------------------|
| macOS | A LaunchAgent, `org.tessos.tess-code-executor` |
| Linux | A user service of systemd, `tess-code-executor` |
| Windows | The `Run` key of the user in the registry |

On Linux and macOS `connect` starts it when it doesn't run.

## What this protects, and what not

- A device can't start anything on the computer with the app, read its files or use other devices. The
  only questions it can ask are those of the [team](../code/index.md), in the name of an agent that runs there.
- What a device sends is git objects, which git checks, and the names in them. They go into the agent's
  own worktree.
- An agent can do on the device what the device's user can. A separate user without administrator
  rights limits that.

## What it keeps

Everything is in `~/.tess-code` on the device, which only its user can open:

| Path | What |
|------|------|
| `bin/` | The program, also under the name `tess-code` for the agents' commands |
| `source/` | The source it was built from, where no built program was sent |
| `run/` | The socket |
| `work/CLIENT/PROJECT/repos/` | A bare repository for each folder of a project |
| `work/CLIENT/PROJECT/runs/AGENT/` | Where the commands of an agent run |
| `work/CLIENT/PROJECT/agents/AGENT/` | The worktrees of an agent that runs there |

`CLIENT` is a random name of the computer with the app, so that several can use one device.

## How files travel

The app makes a commit of a checkout with everything git would add, without touching the checkout, its
index or its branches. Git packs what the other side doesn't have, so a small change is a small
transfer. A command's folder is set to exactly that commit; what git ignores stays, so builds go on
from the last one. The way back is the same.

## Commands

`tess-code add-device` and the app use `install`, `uninstall`, `serve` and `connect`. Agents on the device
use `agents`, `inbox`, `send` and `mcp`, which ask the app over its connection.

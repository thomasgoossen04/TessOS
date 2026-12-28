# tess-agent

Run one request from a terminal as the owner. The agent talks to a tool-capable model through
Strata’s OpenAI-compatible Chat Completions API at `http://127.0.0.1:8080/v1` by default.

## Connection settings

The [wizard](../installer/index.md#the-wizard) writes the tested connection to
`/etc/tessos/ai.conf`. For example, a VM using Strata on the host has

```ini
provider=strata
server=10.0.2.2:8080
model=Qwen4
```

With those settings, run `tess-agent 'Hello'`. The server must accept requests without a key.
The agent uses plain HTTP and sends its requests to `/v1/chat/completions`.
Each of `--host`, `--port` and `--model` overrides the corresponding setting for one session.
With no settings file, supply `--model` and optionally override the loopback address and port.

## Try a request

With Strata serving Qwen4 on the development machine, preview the actions with

```sh
cargo run -p tess-agent -- --simulate --model Qwen4 'install htop'
```

Simulation sends the request to the model and reports each action as simulated. It skips sudo
and leaves the system alone. Use `--port` and `--model` to match the server. Use `--host` only
on a trusted connection because the request and tool results travel over plain HTTP.

## What it knows

The system prompt, [`guides/tessos.md`](../../crates/agent/guides/tessos.md), says what TessOS is,
how to do common things such as changing the theme, and where settings live. The `guide` tool reads
a topic of TessOS's documentation from `/usr/share/tessos/source/docs`, which `tess-source` installs.

## Review actions

Run the agent as the owner in a trusted working directory. Every action but `guide` asks first, on
the controlling terminal or in [Tess](../chat/index.md). Enter `y` or `yes` to approve. Any other
answer ends the turn. The agent sends the request and tool results to the model. Check for secrets
before approving a read or command. Only the two package tools ask for a password.

| Tool | What the owner reviews | What Strata receives |
|------|------------------------|----------------------|
| `install_package` | Fixed pacman command with one package name | Success status |
| `remove_package` | Fixed pacman command with one package name | Success status |
| `guide` | Nothing: it reads shipped documentation | Up to 32 KiB of one topic |
| `shell` | Bash command that looks at the system | Exit status and up to 16 KiB of output |
| `run_command` | Bash command that may change the owner's desktop and files | Exit status and up to 16 KiB of output |
| `read_file` | Relative path | UTF-8 text up to 16 KiB |
| `write_file` | Relative path and complete replacement text with escapes such as `\n` | Byte count |
| `translate` | Language tag and whether to switch to it | How many texts were translated |

`translate` [translates the interface](../translations/index.md): it sends the English texts to the
model and writes the catalog and `language.conf` in the owner's home.

File tools reject absolute paths, parent traversal and symlinks. Writes create missing directories
and replace the whole file atomically, up to 16 KiB. Work in a directory you control to avoid
concurrent path changes. The root snapshot excludes the separate home subvolume.

`shell` starts with only `PATH=/usr/bin` and `HOME`, closed input and a 30-second wait limit.
Linux Landlock grants read and execute access across the filesystem and sets `no_new_privs`.
`run_command` has the session's environment, so it reaches Hyprland and the apps, can write what the
owner can, and waits 60 seconds; `no_new_privs` keeps it from using sudo. Review the whole command. It can read beyond the working directory, use the
network and perform operations outside Landlock's coverage, including changing file modes.
Both report a command that ended even when something it started in the background still runs, with what
was printed until then; that process goes on.
Shell and file errors go back to the model so it can propose a correction.

## Test in the installed VM

With the model on the host, select Strata in the wizard and use the settings above.
After booting the installed system, verify the saved connection without flags.

```sh
tess-agent 'Hello'
tess-agent 'install htop'
pacman -Q htop
sudo snapper -c root list
```

Look for the pair of snapshots snap-pac took around the install in the list. Check the exact
package before approving. A failed package command ends the turn. A turn has no limit on
the actions you approve. It stops when the model makes the same call, or only reads guides, more than
16 times in a row.

Passwords and privileged command output stay on the terminal. Use pacman's query above to
verify installation independently of the answer.

In an empty directory in the guest, exercise the other tools with

```sh
tess-agent --host 10.0.2.2 --model Qwen4 'Run uname -s, write its output to kernel.txt and read it back'
cat kernel.txt
tess-agent --host 10.0.2.2 --model Qwen4 'Replace kernel.txt with the word changed'
cat kernel.txt
```

Approve the first request's actions. For the second, approve any read, then
decline the write. Both reads from `cat` should show `Linux`.

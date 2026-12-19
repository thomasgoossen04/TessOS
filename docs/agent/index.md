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

## Review actions

Run the agent as the owner in a trusted working directory. Every action asks on the controlling
terminal. Enter `y` or `yes` to approve. Any other answer ends the session. The agent sends the
request and tool results to the model. Check for secrets before approving a read or command.

| Tool | What the owner reviews | What Strata receives |
|------|------------------------|----------------------|
| `install_package` | Fixed pacman command with one package name | Success status |
| `shell` | Bash command run as the owner | Exit status and up to 16 KiB of combined stdout and stderr |
| `read_file` | Relative path | UTF-8 text up to 16 KiB |
| `write_file` | Relative path and complete replacement text with escapes such as `\n` | Byte count |

File tools reject absolute paths, parent traversal and symlinks. Writes create missing directories
and replace the whole file atomically, up to 16 KiB. Work in a directory you control to avoid
concurrent path changes. The root snapshot excludes the separate home subvolume.

The shell starts with a clean environment, `PATH=/usr/bin`, closed input and a 30-second wait
limit. Linux Landlock grants read and execute access across the filesystem and sets
`no_new_privs`. Review the whole command. It can read beyond the working directory, use the
network and perform operations outside Landlock's coverage, including changing file modes.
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

Approve the root snapshot to begin the session. Look for its `tess-agent` description in the
snapshot list, alongside snap-pac's transaction snapshots. Each package call needs a separate
approval. Check the exact package and pacman's transaction summary before accepting.
A failed snapshot or package command ends the session. A snapshot already created remains
available. A session accepts at most eight tool calls.

Passwords and privileged command output stay on the terminal. Use pacman's query above to
verify installation independently of the answer.

In an empty directory in the guest, exercise the other tools with

```sh
tess-agent --host 10.0.2.2 --model Qwen4 'Run uname -s, write its output to kernel.txt and read it back'
cat kernel.txt
tess-agent --host 10.0.2.2 --model Qwen4 'Replace kernel.txt with the word changed'
cat kernel.txt
```

Approve the first request's actions. For the second, approve the snapshot and any read, then
decline the write. Both reads from `cat` should show `Linux`.

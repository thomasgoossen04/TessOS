# tess-agent

Run one request from a terminal as the owner. The agent talks to a tool-capable model through
the OpenAI-compatible Chat Completions API at `http://127.0.0.1:8080/v1` by default.

## Try a request

With Strata serving Qwen4 on the development machine, preview the commands with

```sh
cargo run -p tess-agent -- --simulate --model Qwen4 'install htop'
```

Simulation sends the request to the model and reports each command as simulated. It skips sudo
and leaves the system alone. Use `--port` and `--model` to match the server. Use `--host` only
on a trusted connection because the request and tool results travel over plain HTTP.

## Test in the installed VM

With the model on the host, use QEMU's user network gateway from the guest.

```sh
tess-agent --host 10.0.2.2 --model Qwen4 'install htop'
pacman -Q htop
sudo snapper -c root list
```

Approve the root snapshot to begin the session. Look for its `tess-agent` description in the
snapshot list, alongside snap-pac's transaction snapshots. Each package call needs a separate
approval. Check the exact package and pacman's transaction summary before accepting.
Declining a command or a failed command ends the session. A snapshot already created remains
available. A session accepts at most eight tool calls.

The agent sends the model the request and a short tool status. Passwords and command output
stay on the terminal. Use pacman's query above to verify installation independently of the answer.

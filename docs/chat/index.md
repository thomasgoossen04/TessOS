# Tess widget (`Super+T`)

`tess-chat` is the desktop interface to Tess. It opens with `Super+T` (`tess-shell toggle tess`)
as a compact spotlight-like prompt and expands into a chat window on the first prompt or when
opening past conversations.

Theme and icon changes keep the conversation open. A hidden Tess picks up the latest settings
when you bring it back.

## Features

- **Streamed answers**: streams text and reasoning tokens from Strata (or any OpenAI-compatible
  server) on a background worker thread, waking the view via `Cx::waker()`.
- **Shared agent loop & approvals**: uses `tess-agent`'s `Conversation` and `Action` library. Each
  root snapshot, package install, inspection shell command, file read or file replacement pauses
  for an inline approval card. Privileged actions (`snapper`, `pacman`) request the owner's account
  password in a masked `tess_ui::Secret` field and pipe it once to `sudo -k -S`. Declining an
  action makes no changes.
- **Persistent sessions**: `[tess]` sets `persistent = true` in `~/.config/tessos/shell.conf`.
  Closing the window keeps the process and active conversation running; pressing `Super+T` sends a
  toggle notification over the widget's socket to show or hide the window.
- **Past conversations**: conversations are saved under `~/.local/state/tessos/chat/history.json`
  and can be reopened from the **History** sidebar.

## Previewing on a development host

Start a Strata / OpenAI-compatible server on `localhost:8080` and run:

```sh
cargo run -p tess-chat -- --simulate
```

Options: `--host <ip>`, `--port <port>`, `--model <name>` (auto-detected from `/v1/models` when
omitted), `--theme <name>`, `--light` / `--dark`. In `--simulate` mode, action approval cards still
appear so the approval flow and masked password input can be verified safely without modifying the
host.

---
name: tess-auth
description: The password window of the desktop - the polkit agent, and the askpass program for sudo, SSH and Git. Use when using or changing anything in crates/auth, or how a program asks for a password.
---

# tess-auth

What it does and who asks through it: [the docs](../../../docs/auth/index.md).

- `src/lib.rs`: `Conf`, which is `~/.config/tessos/auth.conf`. The Accounts page of `tess-settings`
  writes it.
- `src/agent.rs`: `serve`, the polkit agent on the system bus, and `ask`, the process it runs for each
  request with the request on stdin.
- `src/helper.rs`: polkit's helper behind `/run/polkit/agent-helper.socket`, which runs PAM.
- `src/askpass.rs`: the questions of `sudo`, `ssh` and `git`, and `tess-auth sudo`.
- `src/view.rs`: the window.
- `files/sudo` and `files/tess-askpass`: the scripts other programs find. `session.lua` of `tess-shell`
  starts `serve` and sets `PATH` and `SSH_ASKPASS`.

## Invariants

- Passwords go through pipes and sockets only, never into arguments, files or logs.
- `files/sudo` runs the real `sudo` when anything is missing. A broken one would lock the owner out of
  repairing the system.
- `tess-auth sudo` changes nothing for a `sudo` that is told how to ask (`-S`, `-n`, `-A`).
- Only messages of polkit's own connection are answered; `serve` looks up its address.
- `serve` never opens a window: the graphics driver's memory would stay with it. The window closes when
  its input ends, which is when `serve` does.
- The title is a `tess_ui::section_header`: the window has no title bar, and the window buttons of
  `card_header` would do nothing.
- polkit has one agent for each session. `take_over` ends `hyprpolkitagent`, which the `hyprland.lua` of
  older installs starts.
- The file has `sudo = yes` and `ssh = yes` in that form, as the scripts look for whole lines. A test
  compares them.

## Changing it

`cargo test -p tess-auth`, and `cargo run -p tess-auth -- --simulate` for the window. The rest needs polkit
and a session, so try it in the VM: `pkexec id`, and `sudo -k; sudo id` with the switch on.

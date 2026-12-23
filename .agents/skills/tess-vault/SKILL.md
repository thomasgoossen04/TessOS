---
name: tess-vault
description: The passwords plugin - Bitwarden and Vaultwarden logins, codes and SSH keys in every program through Bitwarden's own client, and a vault on this computer. Use when using or changing anything in crates/vault or pkg/tess-vault.
---

# tess-vault

What it offers and why it works this way: `docs/vault/index.md`. It is a
[plugin](../tess-plugins/SKILL.md): its manifest, hooks, Super+Shift+P, window rule and
`SSH_AUTH_SOCK` are in `pkg/tess-vault`. The client is the package `pkg/tessos-bw`.

## Modules

- `src/conf.rs`: `Conf`, which is `~/.config/tessos/vault.conf`, and checking what the owner typed.
  `email` is empty until a login has worked.
- `src/bw.rs`: `Client`, the commands of `bw`, reading their JSON and saying what their errors mean.
- `src/agent.rs`: the process that holds the session key and the open vault, and the functions with
  which the window asks it for something over `g1::ipc`. It runs OpenSSH's `ssh-agent` for the keys.
- `src/hand.rs`: typing into the window that was in front, with `wtype`, and the clipboard.
- `src/local.rs`: Vaultwarden on this computer: its settings, service and copies.
  `files/tess-vault-local` is the only part that runs as root, through `pkexec`.
- `src/view.rs`: `Vault`, the window. `src/main.rs`: the commands.

## Invariants

- No password or key in a command's arguments, a file or a log. They go through pipes, and what `bw`
  only takes from its environment goes there. The code of a two-step login is an argument, as `bw` has
  no other way; it works once and only with the password.
- The agent running means the vault is open. Locking ends the process, so keep nothing secret
  elsewhere. `ssh-agent` ends with it, also when it is killed.
- A login goes to `vault-client.new` and replaces `vault-client` once it has worked.
- Text to type has no control characters but one Tab, so that no item can press Enter.
- `hand::runs` keeps typed characters on key codes that are harmless in browsers. Test a change to it
  with a login of more than 12 different characters that has signs in it.
- It types only while the window that was in front is in front again, and only what the owner chose.
- `tess-vault-local` takes no arguments and reads nothing of the owner's. The key of the authority is
  deleted before it ends, and the authority is limited to `localhost`.
- `vault.conf` holds no secrets. `hyprland.lua` reads its `email` and `ssh` lines, so keep their form.

## Changing it

`cargo test -p tess-vault`. See the windows with `cargo run -p tess-vault -- --simulate`, and with
`setup` after it. The rest needs Hyprland and a server: use the VM.

- Vaultwarden limits login attempts. Set `LOGIN_RATELIMIT_MAX_BURST` on a test server.
- Set `BITWARDENCLI_APPDATA_DIR` when you try `bw` by hand, or it uses the owner's account.
- Accounts made in a recent web vault have another encryption (V2) than older ones. "Please update
  your app" from the server means that `tessos-bw` needs a newer release. Test with both kinds.
- `bw` refuses servers without `https://`.

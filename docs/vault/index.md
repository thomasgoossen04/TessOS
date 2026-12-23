# Passwords

`tess-vault` is a [plugin](../plugins/index.md) that brings a [Bitwarden](https://bitwarden.com) or
[Vaultwarden](https://github.com/dani-garcia/vaultwarden) vault to every program. The vault itself is
handled by Bitwarden's own command line client, [`bw`](https://bitwarden.com/help/cli/). The package
`tessos-bw` brings it from a pinned release, because servers refuse clients that are too old for an
account and Arch's package can be months behind. It keeps its data in
`~/.local/share/tessos/vault-client`, apart from a `bw` of your own.

## Setting it up

The setup opens when the plugin is turned on, and with `tess-vault setup`. It asks where your
passwords are:

| Choice | What happens |
|--------|--------------|
| My own server | Enter its address, your email and your master password. The address has to use `https://` |
| Only on this computer | Installs Vaultwarden [on this computer](#a-vault-on-this-computer) and opens its page to make an account |
| bitwarden.com, bitwarden.eu | Enter your API key, which is needed once, and your master password |

If your account has two-step login, it asks for the code as well. Codes from an authenticator app,
YubiKeys and email work. An API key needs no code.

## Using it

**Super+Shift+P** opens your passwords. The logins that fit the window you were in come first.

| Key | What it does |
|-----|--------------|
| `Enter` | Goes back to that window and types the user name, Tab and the password. It doesn't press Enter |
| `Ctrl+P`, `Ctrl+U`, `Ctrl+O` | Copies the password, user name or one-time code |
| `Enter` on a note, card or SSH key | Copies its text, number or public key |

What is copied can be pasted for 45 seconds, and is marked as a password so that clipboard histories
leave it out. **New login** saves one, with a generated password if you like.

TessOS's own apps don't take typed logins; `Enter` copies the password there.

Nothing is typed without your choice: the title of a window is only used for the order, as a website
can give itself any title.

Websites are easier with Bitwarden's own browser extension, which also does passkeys. The settings
have a button for it and show the address to enter.

Items for which Bitwarden's apps ask the master password again are handed over here without it.

## Locking

The vault asks for the master password the first time you open it in a session, and again when you
haven't opened it for 12 hours. The time goes on while the computer sleeps. **Settings** changes it,
from 15 minutes to a week, and can lock the vault whenever the screen locks. `tess-vault lock` locks
it at once.

An agent holds the open vault in memory, so that the window opens at once. It ends to lock the vault,
and nothing of the vault is on the disk unencrypted. It fetches changes from other devices when it
starts and every hour. Without a connection you can open the vault as it was last fetched, but not
save to it.

While the vault is open, any program you run can ask the agent for its passwords, as with every
password manager that has a command line. Choose a shorter time if that worries you. The shell
commands of [Tess](../agent/index.md) run only after you approve each of them.

## SSH keys

SSH keys in the vault work for `ssh` and `git` in programs opened after the setup: `SSH_AUTH_SOCK`
points to an `ssh-agent` that has them while the vault is open. While it is locked, `ssh` goes on with
the keys in `~/.ssh`. Connections don't count as using the vault. An agent you have set up yourself
stays, and **Settings** turns this off.

## A vault on this computer

Vaultwarden runs as the service `tess-vault-server` of the owner, with its data in
`~/.local/share/tessos/vault`. It listens on `127.0.0.1` only, from port 8222 on, and takes no
further accounts after the first login.

**It is the only copy.** `Save a copy` in Settings, or `tess-vault backup FOLDER`, writes one that is
encrypted with the master password, to keep on another device. To go back to a copy, stop the service,
put its `db.sqlite3` and `attachments` in the data folder in place of what is there, and start it:

```sh
systemctl --user stop tess-vault-server
```

The browser extension accepts no address without `https://`, so the server has a certificate for
`localhost`. An administrator approves a script that makes a certificate authority, signs the
certificate, has the computer trust the authority and deletes the authority's key. The authority is
limited to the name `localhost`, and without its key nobody can sign anything else with it. Removing
the plugin's package takes the trust back.

## Removing it

Turning the plugin off locks the vault, stops the server on this computer and keeps the vault. **Log
out** in Settings removes the account and its encrypted copy from this computer.

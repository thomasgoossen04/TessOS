# tess

`tess` forks TessOS apps: it builds them on the system from your copy of the source, and keeps your
changes through updates.

## Using it

| Command | What it does |
|---------|--------------|
| `tess fork <app>` | Builds the app from your source and installs it in place of the shipped one |
| `tess build [<app>]` | Builds your forks again after you edit them |
| `tess update` | Updates the system, replays your changes on the new source and rebuilds the forks |
| `tess reset <app>` | Returns the app to the shipped version and drops your changes to it |
| `tess continue` | Goes on with an update after you resolve its conflicts |
| `tess keep` | Gives up a conflicting update and stays on your forks |
| `tess status` | Lists the forks |
| `tess ai on`, `tess ai off` | Lets [the AI](../agent/index.md) resolve conflicts, or not; it starts off |

An app is named with or without `tess-`, such as `aur`, `setup` or `titlebars`. Run `tess` as
yourself: it asks for your password where pacman needs it. The first build installs Rust and
downloads the crates the apps use.

## How it works

The `tess-source` package puts the source of TessOS and of g1 in `/usr/share/tessos/source`. Your
copy is a git repository in `~/.local/share/tessos/source`, which holds:

- `upstream`: each shipped release as a commit.
- `local`: your edits on top, which updates rebase. `tess` commits what you have not.

A fork is the app's own package built with `epoch=1`. pacman never takes a repository package for
newer than a fork, so `pacman -Syu` leaves it installed and only says that it is newer than the
repository's. An installed `tess-` package with an epoch is how `tess` knows the forks, so rolling
back a [snapshot](../architecture.md) rolls them back too.

`tess reset` keeps the edits it drops as `refs/tess/before-reset`. It drops the app's own folders
(`crates/<app>`, `pkg/tess-<app>`, `plugins/<app>`); edits to shared code stay until no app is forked.

[Title bars](../titlebars/index.md) are compiled again by a pacman hook when Hyprland changes. A
forked plugin is rebuilt by `tess update`, so update with it.

## Testing in the VM

Updating needs a repository newer than the installed one. On the development machine, commit a
change, run `cargo xtask repo` and serve it with `python -m http.server -d out/repo 8000`. In the
VM, installed from an ISO of the same checkout so that it trusts the [signatures](../packages/index.md#signatures),
make `Server = http://10.0.2.2:8000` the first server of `[tessos]` in `/etc/pacman.conf`.

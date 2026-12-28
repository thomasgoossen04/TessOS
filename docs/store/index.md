# App Store (`tess-store`)

`tess-store` is TessOS's built-in app store and package manager, installed by default on every
system. Its library (`tess_store`) holds the shared package query, update check and update UI logic
used by both `tess-store` and `tess-settings` (*System → Updates*), and the page of the
[plugins](../plugins/index.md).

## Views

- **Discover** (`--page discover`): curated applications grouped by category (*Browsers*,
  *Development*, *Creative & Media*, *Productivity*, *Gaming*, *System & Tools*), including optional TessOS apps like [Fiction Writer](../fiction-writer/index.md), with one-click
  *Install* and *Remove* actions.
- **Plugins** (`--page plugins`): the [plugins](../plugins/index.md), with *Install*, *Remove* and a switch for
  installed ones. A plugin's package that is installed or removed on another page is set up or cleaned up the same way.
  Settings has the same page.
- **Search** (`--page search`): live package search across official Arch repositories (`pacman -Ss`)
  and the AUR (`yay -Ss --aur`), with a source toggle (*Official + AUR* / *Official only*).
- **Installed** (`--page installed`): virtualized list of installed packages filtered by *Explicit*,
  *TessOS*, *AUR* or *All*, showing forked TessOS packages and *Remove* buttons.
- **Updates** (`--page updates`): shared update dashboard grouping pending *TessOS*, *Official* and
  *AUR* updates, with *Check for updates*, *Update system* (`pacman -Syu`) and *Update all*
  (`pacman -Syu` + `yay -Sua`). A running update shows how many packages it has downloaded and
  installed. Closing the window doesn't stop it.

- **Snapshots** (`--page snapshots`): earlier states of the system, what changed after each, and
  [rolling back](snapshots.md), shared with Settings.

## Shared update logic

A check fetches the package lists into a copy of its own with `checkupdates`, so it needs no password
and sees what the servers have at that moment. When they can't be fetched the page says so, and shows
what the lists of the last `pacman -Sy` have.

Below the updates are the [forked apps](../cli/index.md), which updates leave on the owner's build.

`tess-settings` embeds the same `tess_store::pacman` and `tess_store::updates_ui` modules on its
**Updates** page (`tess-settings --page updates`) and runs privileged updates through its shared
administrator password dialog.

The AUR is built as the owner by `yay`, which runs `sudo` itself. sudo's ticket is for a terminal or,
without one, for the process that asked, so yay can't use one the app has. The app checks the
password once and then gives it to each prompt of yay's sudo on its input. Closing the window leaves
yay running; a step that asks for the password after that fails.

## Running outside TessOS

Pass `--simulate` (`cargo run -p tess-store -- --simulate`) to preview the catalog, search,
installed list and updates without touching the host's packages.

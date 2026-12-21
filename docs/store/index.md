# App Store (`tess-store`)

`tess-store` is TessOS's built-in app store and package manager, installed by default on every
system. Its library (`tess_store`) holds the shared package query, update check and update UI logic
used by both `tess-store` and `tess-settings` (*System → Updates*).

## Views

- **Discover** (`--page discover`): curated applications grouped by category (*Browsers*,
  *Development*, *Creative & Media*, *Productivity*, *Gaming*, *System & Tools*) with one-click
  *Install* and *Remove* actions.
- **Search** (`--page search`): live package search across official Arch repositories (`pacman -Ss`)
  and the AUR (`yay -Ss --aur`), with a source toggle (*Official + AUR* / *Official only*).
- **Installed** (`--page installed`): virtualized list of installed packages filtered by *Explicit*,
  *TessOS*, *AUR* or *All*, showing forked TessOS packages and *Remove* buttons.
- **Updates** (`--page updates`): shared update dashboard grouping pending *TessOS*, *Official* and
  *AUR* updates, with *Check for updates*, *Update system* (`pacman -Syu`) and *Update all*
  (`pacman -Syu` + `yay -Sua`).

## Shared update logic

`tess-settings` embeds the same `tess_store::pacman` and `tess_store::updates_ui` modules on its
**Updates** page (`tess-settings --page updates`) and runs privileged updates through its shared
administrator password dialog.

## Running outside TessOS

Pass `--simulate` (`cargo run -p tess-store -- --simulate`) to preview the catalog, search,
installed list and updates without touching the host's packages.

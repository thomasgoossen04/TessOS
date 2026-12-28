# The model store

`tess-models` keeps one copy of every AI model in `/var/lib/tessos/models`, whichever app asks for
it. The store is the btrfs subvolume `@models`, so root snapshots and rollbacks leave it alone. The
installer creates it, writable by the `wheel` group.

## Using it

| Command | What it does |
|---------|--------------|
| `tess-models list` | Where the store is, and each model with its size |
| `tess-models add PATH [--name NAME]` | Moves a model's file or folder into the store and leaves a link where it was |
| `tess-models link NAME PATH` | Links a stored model to where another app looks for it |
| `sudo tess-models move FOLDER` | Moves the store to an empty folder on another drive |
| `sudo tess-models restore` | Moves it back to the system drive |

Programs with a setting for their download folder use the store directly: `/etc/environment` points
Hugging Face libraries (`HF_HUB_CACHE`) and llama.cpp (`LLAMA_CACHE`) at folders in it.
[Strata](../strata/index.md) is given `strata/` in it with `--data-dir`. Any other app gets a link.

## Moving it

The path never changes, so links and settings stay valid. The folder on the other drive is bind
mounted over the store, and `tess-models.service` mounts it at each start.

- The folder must be empty and on btrfs, ext4 or xfs. It must not be in the system's root
  subvolume, which a rollback rewinds, nor in the root of an earlier rollback.
- Close the apps using models first. A move is refused while files in the store are open. What is
  written while the files are copied is copied once more after the store is unmounted, before
  anything is removed.
- An encrypted drive has to be unlocked at boot, through `/etc/crypttab`.
- Files are copied and found through the drive's own mount before the old copy is removed, so the
  old drive needs no free space and the new one needs room for every model.
- Where the store is, is written in `.location` in the `@models` subvolume. It is outside the root
  snapshots, so a rollback keeps the move.
- While the drive is away the store is empty and read-only, so nothing is downloaded to the system
  drive by mistake. Connect the drive and run `sudo tess-models mount`.

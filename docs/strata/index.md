# Strata on this computer

The installer can set the new system up to run a model itself with
[Strata](https://github.com/Niko1221/Strata). `tess-strata` (`crates/strata`) reads Strata's model
list for the installer and serves the chosen model on the installed system.

## At installation

Choosing **Strata on this computer** installs Strata's Terminal into memory on the live system, with
Strata's own installer, which checks the release's checksum and signature. It runs as `nobody`. The
list is what Strata's catalog offers, with each download's size and whether it fits:

- **Disk:** the model and about 30 GB for the system must fit on the chosen disk. A model that does
  not can't be chosen. Strata's own disk verdict is left out, since it counts the live system's
  temporary folder.
- **Memory:** what Strata says the model needs, against the machine's.
- **Graphics card:** Strata's verdict. A card it can't read in the live system, such as an NVIDIA
  card before its driver runs, is left out, and the page says so.

Strata has no command that prints this list, so a short script (`src/catalog.py`) reads its catalog
with the Python Strata ships.

The installer writes the choice to `/etc/tessos/strata.conf`, points
[the agent](../agent/index.md#connection-settings) at `127.0.0.1:8080` with the model's name, and
enables `tess-strata@<owner>.service`. Nothing of the model is downloaded during installation, so a
failed download cannot stop it.

## On the installed system

[Desktop setup](../setup/index.md) shows the download as its first step.

The service runs as the owner. The first time it installs Strata in `~/.local/share/strata` and runs
`strata launch`, which fetches the engine for the card and the model into
`/var/lib/tessos/models/strata` in [the model store](../models/index.md), and serves it on this
computer only, without an API key. The settings are saved as the Strata preset `tessos`, which later
starts use, so changes made to that preset stay.

| To | Run |
|----|-----|
| Follow the download | `journalctl -fu tess-strata@$USER` |
| Try again now | `sudo systemctl restart tess-strata@$USER` |
| Stop it, or start it again later | `sudo systemctl disable --now tess-strata@$USER`, `enable --now` |

A failed start is tried again each minute, and a download continues where it stopped.

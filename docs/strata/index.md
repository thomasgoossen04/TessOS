# The model on this computer

The installer can set the new system up to run a model itself. `tess-strata` (`crates/strata`) holds
the list of small models, reads Strata's list for the larger ones and serves the chosen model on the
installed system.

| Models | Served by | Download | Why |
|--------|-----------|----------|-----|
| Qwen3.5 2B, **4B** (the default), 9B | `llama-server` of [llama.cpp](https://github.com/ggml-org/llama.cpp) | 1.3 to 5.7 GB | Enough for everyday questions; Strata runs no model this small |
| Strata's catalog | [Strata](https://github.com/Niko1221/Strata) | about 12 GB and up | Far more capable, on a computer that can hold them |

The small models are light enough to chat and suggest apps. Diagnosing and repairing a system asks
more of a model than they give.

## At installation

Choosing **A model on this computer** offers the small models at once. Meanwhile it installs Strata's
Terminal into memory on the live system, with Strata's own installer, which checks the release's
checksum and signature and runs as `nobody`, and adds Strata's catalog to the list. The list can be
searched. By default it leaves out what the computer can't run well, which a checkbox turns off.
Each model is shown with its download's size and whether it fits:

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

The service runs as the owner. For a small model it runs `llama-server`, which downloads the model
from Hugging Face into `/var/lib/tessos/models/llama.cpp` and serves it on this computer only. The
installer adds `llama-cpp` and `ggml-vulkan` for it, so that any maker's graphics card is used.

For a Strata model, the first time it installs Strata in `~/.local/share/strata` and runs
`strata launch`, which fetches the engine for the card and the model into
`/var/lib/tessos/models/strata` in [the model store](../models/index.md), and serves it on this
computer only, without an API key. The settings are saved as the Strata preset `tessos`, which later
starts use, so changes made to that preset stay.

Strata keeps no model files under `/var/lib`, and follows links back there. `srv-tessos.mount`
therefore shows `/var/lib/tessos` at `/srv/tessos` from each start, and Strata is given
`/srv/tessos/models/strata`, by the service and in the preset that a `strata` command run by hand
uses. The mount is recursive, so it follows the store when `tess-models` moves it.

| To | Run |
|----|-----|
| Follow the download | `journalctl -fu tess-strata@$USER` |
| Try again now | `sudo systemctl restart tess-strata@$USER` |
| Stop it, or start it again later | `sudo systemctl disable --now tess-strata@$USER`, `enable --now` |

A failed start is tried again each minute, and a download continues where it stopped.

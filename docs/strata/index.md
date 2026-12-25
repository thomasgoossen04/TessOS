# The model on this computer

TessOS can run a model itself. `tess-strata` (`crates/strata`) holds the models `llama-server` runs,
reads Strata's list for the larger ones and serves the chosen model on the installed system.

| Models | Served by | Download | Graphics memory | Why |
|--------|-----------|----------|-----------------|-----|
| Qwen3.5 2B, **4B** (the default), 9B | `llama-server` of [llama.cpp](https://github.com/ggml-org/llama.cpp) | 1.3 to 5.7 GB | all of the model | Enough for everyday questions; Strata runs no model this small |
| Gemma 4 26B-A4B, Qwen3.6 35B-A3B | `llama-server`, experts in memory | 17 and 22 GB | about 3 GB | Far better answers and tool use, on a computer with 24 or 32 GB of memory and any graphics card |
| Strata's catalog | [Strata](https://github.com/Niko1221/Strata) | about 12 GB and up | what the card has | The most capable, on a computer that can hold them |

The small models are light enough to chat and suggest apps. Diagnosing and repairing a system asks
more of a model than they give.

The middle row is mixtures of experts: of their 26 or 35 billion weights only 3 to 4 billion work on
each word, the experts each word picks. `llama-server` keeps all experts in memory (`--cpu-moe`)
and only the rest, with the conversation, on the graphics card. The processor reads only the experts
a word uses, so answers still come at about 15 to 30 tokens a second on a desktop with DDR5 memory,
and the card keeps room for games. They come from Unsloth's 4-bit builds (`UD-Q4_K_M`).

## The list

`tess_strata::llama_models()` gives the models `llama-server` runs and `catalog` Strata's, each
with its download's size and the memory it needs. Strata has no command that prints its list, so a
short script (`src/catalog.py`) reads its catalog with the Python Strata ships. If Strata is missing,
`catalog` first installs it in the owner's home folder, as the owner, with Strata's own installer,
which checks the release's checksum and signature. Strata's verdict on the graphics card leaves out a
card it can't read, such as an NVIDIA card before its driver runs.

The owner chooses from both lists on the [AI page of Settings](../settings/index.md#ai).

The choice is written to `/etc/tessos/strata.conf`,
[the agent](../agent/index.md#connection-settings) is pointed at `127.0.0.1:8080` with the model's
name, and `tess-strata@<owner>.service` is started, which downloads the model. The first choice also
enables it; **Start with the computer** on the same page changes that.

## On the installed system

The [AI page of Settings](../settings/index.md#ai) shows what the model is doing: the download with
its progress, loading, ready, paused for a game, or why it failed. `tess_strata::status::read` reads
that from the service's state, the size of the files downloaded so far, whether the server answers
and the service's last `Error:` line in the journal.

The service runs as the owner. For a model of llama.cpp it runs `llama-server`, which downloads the
model from Hugging Face into `/var/lib/tessos/models/llama.cpp` and serves it on this computer only.
Settings adds `llama-cpp` and `ggml-vulkan` for
it, so that any maker's graphics card is used.

For a Strata model, it installs Strata if it is missing in `~/.local/share/strata` and runs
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
| Stop it, or start it again later | `sudo systemctl stop tess-strata@$USER`, `start` |
| Keep it from starting with the computer, or undo that | `sudo systemctl disable tess-strata@$USER`, `enable` |

A failed start is tried again each minute, and a download continues where it stopped.

## While a game runs

A game that finds the graphics card full won't start, so the model gives the card back while one
runs. Every three seconds the service looks for a game among the owner's processes:

- a game Steam started, which has `SteamGameId` in its environment (Steam itself has not);
  [Windows programs](../proton/index.md) that are no games have it too, and `TESSOS_NO_GAME` beside it;
- a game started with `gamemoderun`, which preloads `libgamemodeauto`;
- the flag `/run/user/<uid>/tessos-games`, for any other game: `tess-strata --games on` sets it and
  `tess-strata --games off` clears it, and **Free the graphics card now** in Settings does both. It counts
  as a game for as long as it is set, whether or not one runs, and is gone after a restart.

While one runs, `llama-server` is started again on the processor alone (`--device none`). It still
answers, more slowly. Strata needs the card, so it is stopped (`strata launch --stop`) and started
again from its preset when the game has ended. Since a game is noticed once it runs, a model of
llama.cpp with its experts in memory, which keeps only about 3 GB on the card, leaves room for it to
start.

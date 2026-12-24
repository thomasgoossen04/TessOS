---
name: tess-strata
description: The model on this computer - the llama.cpp models (small ones and mixtures of experts with their experts in memory), Strata's model list, the chosen model, the service that downloads and serves it and gives the graphics card to games. Use when using or changing anything in crates/strata.
---

# tess-strata

What it does and the files and service it uses: `docs/strata/index.md`.

## Modules

- `src/lib.rs`: `LLAMA_MODELS` (family `llama`, each with its Hugging Face source and whether its
  experts stay in memory), the chosen model, Strata's list
  (`catalog`) and running its installer (`install`). `tess-settings` offers both lists.
- `src/games.rs`: whether a game runs (Steam's `SteamGameId`, `gamemoderun`'s preload, or the flag
  file in `/run/user/<uid>`). `TESSOS_NO_GAME`, which `tess-proton` sets for plain apps, overrules
  them.
- `src/status.rs`: what the model is doing for the apps that show it (Settings' AI page): the
  service's state, the bytes downloaded (files under the model's folder whose path holds its
  repository's name, not following the Hugging Face cache's links), whether the server answers and
  the last `Error:` line of the journal. It runs commands, so callers run it off their UI thread.
- `src/catalog.py`: run with Strata's Python to print the list.
- `src/main.rs`: what the service runs: `llama-server` for a model of `LLAMA_MODELS`, otherwise
  Strata, and it keeps running to watch for games. Either way it writes `strata-ready` once the
  model answers, which setup waits for. `tess-strata --games on|off` sets or clears the flag.
- `files/tess-strata@.service`: the service, per owner.

Settings writes `/etc/tessos/strata.conf` and `/etc/tessos/ai.conf` and starts the service
(`crates/settings/src/ai.rs`). The package is `pkg/tess-strata/PKGBUILD`.

## Invariants

- `main` returns its errors, which print as `Error: "…"`; `status` shows that line as why it failed.
- The name in `ai.conf` is the one the server serves: `Catalog.model_name_of` for Strata, the
  `--alias` for a model of llama.cpp.
- The choice's parts are single arguments: `Choice::check` rejects anything that reads as an option.
- Nothing downloaded runs as root: `install` and `catalog` run as the owner.
- The server listens on this computer only, since it has no API key.
- While a game runs nothing of the model is on the graphics card: `llama-server` runs with
  `--device none` and Strata is stopped. Outside games a model with `experts_in_ram` runs with
  `--cpu-moe`, so it keeps only about 3 GB on the card.
- A `LLAMA_MODELS` entry's `source` is `repository:quantization` as `llama-server -hf` takes it.
  Unsloth names its mixture-of-experts builds `UD-Q4_K_M`, its dense ones `Q4_K_M`. The name the
  server serves is the model in lower case.
- Strata is given `/srv/tessos/models/strata`: it refuses `/var/lib` and resolves links.
  `files/srv-tessos.mount` is a recursive bind of `/var/lib/tessos`, so that it follows a moved store.
- `catalog.py` reads Strata's internal catalog. After a Strata release changes it, the AI page
  of Settings shows an error and the models of llama.cpp still work.

## Changing it

`cargo test -p tess-strata` and `cargo test -p tess-settings`. A new model of llama.cpp needs the
`llama-cpp` package of the installed system to know its architecture. To try the list against an installed
Strata: `"$S/python/bin/python3" -I -B -c "$(cat crates/strata/src/catalog.py)" "$S"`, where `$S` is
`~/.local/share/strata/terminal/current`. Downloading and serving need a supported graphics card.

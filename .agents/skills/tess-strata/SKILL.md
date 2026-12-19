---
name: tess-strata
description: The model on this computer - the small llama.cpp models, Strata's model list for the installer, the chosen model and the service that downloads and serves it. Use when using or changing anything in crates/strata.
---

# tess-strata

What it does and the files and service it uses: `docs/strata/index.md`.

## Modules

- `src/lib.rs`: the small models (family `llama`), the chosen model, Strata's list and running its
  installer. `tess-installer`
  uses it.
- `src/catalog.py`: run with Strata's Python to print the list.
- `src/main.rs`: what the service runs: `llama-server` for a small model, otherwise Strata. Either
  way it writes `strata-ready` once the model answers, which setup waits for.
- `files/tess-strata@.service`: the service, per owner.

The installer writes `/etc/tessos/strata.conf` and `/etc/tessos/ai.conf` and enables the service
(`crates/installer/src/plan.rs`). The package is `pkg/tess-strata/PKGBUILD`.

## Invariants

- The name in `ai.conf` is the one the server serves: `Catalog.model_name_of` for Strata, the
  `--alias` for a small model.
- The choice's parts are single arguments: `Choice::check` rejects anything that reads as an option.
- On the live system nothing downloaded runs as root.
- The server listens on this computer only, since it has no API key.
- Strata is given `/srv/tessos/models/strata`: it refuses `/var/lib` and resolves links.
  `files/srv-tessos.mount` is a recursive bind of `/var/lib/tessos`, so that it follows a moved store.
- `catalog.py` reads Strata's internal catalog. After a Strata release changes it, the installer's
  page shows an error and the other choices still work.

## Changing it

`cargo test -p tess-strata` and `cargo test -p tess-installer`. To try the list against an installed
Strata: `"$S/python/bin/python3" -I -B -c "$(cat crates/strata/src/catalog.py)" "$S"`, where `$S` is
`~/.local/share/strata/terminal/current`. Downloading and serving need a supported graphics card.

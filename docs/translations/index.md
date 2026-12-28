# Interface translations

TessOS apps are written in English and can show their interface in another language from a JSON
catalog, which the owner usually has Tess make.

## Choosing a language

`~/.config/tessos/language.conf` holds `language = <tag>`, such as `nl`, `de` or `pt-BR`. Without it
`/etc/tessos/language.conf` counts, and without that the interface is English. Settings offers the
languages that have a catalog under Date & time, and open apps change at once. A window's title
keeps its language until the app is started again. The files in `/etc` are read when a program
starts.

## Catalogs

A catalog is `<tag>.json` in `~/.config/tessos/translations/`, or in
`/usr/share/tessos/translations/` for the whole computer. Its format, placeholders and plural forms
are those of [g1-uic](../../g1/docs/uic/index.md#catalogs). `pt-BR` falls back to `pt.json`, the
owner's catalog comes before the system's, and a file that can't be read, or that names a
placeholder its English lacks, is passed over. Text no catalog has shows in English.

The login screen runs as a user of its own, so it follows only `/etc/tessos/language.conf` and
`/usr/share/tessos/translations/`.

`/usr/share/tessos/translations/en.json` lists every text of the interface.

## Translating

The agent's `translate` tool takes a language tag, sends the English texts the owner's catalog lacks
to the model in batches and writes `~/.config/tessos/translations/<tag>.json`, then sets the
language unless told not to. It keeps only answers that have every placeholder of their English, and
saves after each batch, so running it again carries on from there. Entries already in the catalog
stay, hand edits included. A catalog that is not a JSON object is left alone.

## What stays English

Only what a person reads in the interface is translated. Text that is parsed, stored, logged or
sent to a model stays as it is: file and folder names, config keys and values, commit messages,
prompts.

## For developers

Wrap interface text in `tr!`, or `trn!` for text with a number, from `g1::uic`. The `new-app` skill
has the rules. `cargo xtask translations` collects the texts into `translations/en.json`, which the
`tess-shell` package installs, and the full check fails when that file is out of date.

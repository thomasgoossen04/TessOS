---
name: tess-fiction-writer
description: Direct fiction drafts, review chapters and keep a Markdown series in Git. Use when using or changing anything in crates/fiction-writer.
---

# tess-fiction-writer

Read [Fiction Writer](../../../docs/fiction-writer/index.md) for the page layout, providers and backup workflow.

- `src/main.rs` owns the themed window, page selection, local recovery and background agent and push jobs.
- `src/agents.rs` sends the direction to the editor and passes a chapter brief to the writer. Keep Tess on
  `tess_agent::Strata::load_saved` with only the series lookup tool. CLI programs get a disposable copy
  of accepted pages, with the working text and instructions on stdin.
- `src/series.rs` owns the repository lock, Markdown paths, recovery file, scoped commits and optional pushes.
  Validate all path components including recovered keys. Skip links. Keep unfinished drafts out of the index
  of references and out of Git history. Only the human accepts changes.

Run `cargo test -p tess-fiction-writer` and `cargo build -p tess-fiction-writer`. Tests use a fake server,
a stand-in CLI and a temporary local repository. Keep tests offline and never push. For installation,
build with `cargo xtask dev --pkg tess-fiction-writer --pkg tess-store` and use Discover in the VM.
Keep the package, desktop ID, icon and Store catalog entry in sync. The app is optional.

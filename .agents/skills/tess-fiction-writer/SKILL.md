---
name: tess-fiction-writer
description: Direct fiction drafts, review chapters and keep a Markdown series in Git. Use when using or changing anything in crates/fiction-writer.
---

# tess-fiction-writer

Read [Fiction Writer](../../../docs/fiction-writer/index.md) for the page layout, providers and backup workflow.

- `src/main.rs` owns the themed window, the page editor, local recovery and background agent and push jobs.
  An agent job locks the other pages, since its answer goes to the open page. A push locks nothing.
  Report results with `say` and `fail`, which show in the bar at the bottom.
  A page shows formatted (`reading`, a `DocumentView`) or as text. A saved page without changes opens formatted.
- `src/sidebar.rs` lists every page by what it is. It collects one `Go` per frame and follows it after
  the elements are built. A click on a page opens the editor from everywhere.
- `src/home.rs` holds the list of series and the overview. `src/dialogs.rs` holds the new page, backup
  and discard dialogs.
- `src/master.rs` runs the story chat, an interactive CLI called the master in the code, in a per-series Desk outside the Git checkout. Keep Pi's
  provider config separate from the owner's global settings. Use `tess_code::PreviewTabs` for live
  pages. `take` copies a proposal to `Taken/` when the owner opens it, and `saved`
  removes it once its page is saved, unless the agent changed it in between. Watch the Desk for proposals and Open.txt or Close.txt requests. Match the rules given to
  the agents to the folder names, validated page keys, the names of the buttons and the writer handoff. The working folder is
  separate storage, not a sandbox. Keep CLI permissions visible to the owner.
- `src/layout.rs` has every setting of a book in one table, `settings`. The page, `Layout.txt` and its
  checks all come from it, so a new setting needs the field, its default, a line there and its use in
  `pdf.rs` or `epub.rs`.
- `src/book.rs` makes the chapters of a book from saved pages, as a small tree out of g1's Markdown.
  `src/pdf.rs` turns that into typst source, with all text as escaped strings, and runs `typst` in a
  private folder. `src/epub.rs` writes the EPUB and its ZIP file. Keep it valid for `epubcheck`.
- `src/export.rs` holds the book page, its threads and the agent's requests. `Master` reports
  `Layout.txt` and `Export.txt` as `Ask`, and answers go to `Result.txt`.
- `src/agents.rs` handles page actions and the writer. A master brief skips the editor call. Keep Tess on
  `tess_agent::Strata::load_saved` with only the series lookup tool. One-shot CLI programs get a disposable copy
  of accepted pages, with the working text and instructions on stdin.
- `src/series.rs` owns the repository lock, Markdown paths, recovery file, scoped commits and optional pushes.
  Validate all path components including recovered keys. Skip links. Keep unfinished drafts out of the index
  of references and out of Git history. Only the human accepts changes.
  Deleting a series moves it and its chat folder to the trash with `gio`, under the series lock.

Use the owner's words in the interface: story chat, page, save, backup. Keep words such as master, desk,
accept and origin out of it. Leave `width(0.)` off growing columns that hold wrapping text, which is then
measured one letter wide. The tests click through the app and check that it fits the smallest window in
every theme. Give a control an id and add it there when it could be cut off.

Run `cargo test -p tess-fiction-writer` and `cargo build -p tess-fiction-writer`. Tests that need typst
pass without it, so have it on the PATH when you change `pdf.rs`. Tests use a fake server,
a stand-in CLI and a temporary local repository. Keep tests offline and never push. For installation,
build with `cargo xtask dev --pkg tess-fiction-writer --pkg tess-store` and use Discover in the VM.
Keep the package, desktop ID, icon and Store catalog entry in sync. The app is optional.

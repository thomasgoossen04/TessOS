---
name: tess-fiction-writer
description: Direct fiction drafts, review chapters and keep a Markdown series in Git. Use when using or changing anything in crates/fiction-writer.
---

# tess-fiction-writer

Read [Fiction Writer](../../../docs/fiction-writer/index.md) for the page layout, providers and backup workflow, and
[Pictures and art](../../../docs/fiction-writer/art.md) for pictures and models.

- `src/main.rs` owns the themed window, the page editor, local recovery and background agent and push jobs.
  An agent job makes the other pages read only, since its answer goes to the edited page, `key`. A push locks nothing.
  Report results with `say` and `fail`, which show in the bar at the bottom.
  `Shown` is how a page shows: formatted (a `DocumentView`), as text, or as its changes. A saved page
  without changes opens formatted.
- `src/diff.rs` compares the unsaved text with the saved page, by paragraph and then by word, and writes the
  HTML that `compared` shows. g1's `diff_view` is for code: it marks whole lines and doesn't wrap them.
  The comparison is made again only when a text or the theme changes.
- `src/sidebar.rs` lists every page by what it is. It collects one `Go` per frame and follows it after
  the elements are built. A click on a page opens the editor from everywhere. `Shelves` draws the parts that
  fold, and `reveal` unfolds and scrolls to a page once when it opens.
- `src/tabs.rs` draws the strip of tabs above pages and the chat. `follow_tabs` derives it each frame from the
  open files of `Master` and the page that shows, so opening something needs no call. `Accepted/` and `Working/`
  copies share the tab of their page. Open pages with `open_page`: while a job runs it sets `reading`, a page
  shown in place of `key`, and never touches the draft. Use `open_key` for what shows and `key` for what is edited.
  `tabs_height` is part of every height that a page works out.
- `src/groups.rs` reads and checks `Groups.txt`, sorts the pages of a folder into a tree of `Shelf` and makes blocks
  for a long story without groups. `HELP` is the format as the agent sees it, above its copy in the Desk. The series
  repository has the file without `HELP`. Only `Series` writes it: `set_groups` for the agent, and `change`
  for renamed and deleted pages. Call `Master::tell_groups` after either changes it.
- `src/folds.rs` keeps what is folded in `Folds.txt` beside the Desk. A part that the owner never touched has
  the state its caller gives, so a new group needs no entry.
- `src/changes.rs` renames and deletes pages. The sidebar's right-click menu, the dialogs and the chat's
  `Changes/` files all make a list of `Change`, and only `apply` carries one out: `Series::change` first,
  then `Master::changed` for the chat's folder, then the open page. Always ask the owner before `apply`.
- The prelude is the list of pages in `Prelude.txt` of the series repository. Only `Series` writes it,
  and `change` keeps it in step with renamed and deleted pages. `Task` puts the saved text of its pages
  before the brief in the writer's prompt.
- `src/numbers.rs` reads chapter numbers in digits or English words, puts them in front of titles and has
  `order`, which sorts pages everywhere. Don't list the keys of a `Library` unsorted.
- `src/links.rs` makes Markdown links and whole paths follow a renamed page. A page stays in its folder.
- `src/home.rs` holds the list of series, the overview, and the jobs that import a series and bring in pages
  (`pull`). `src/dialogs.rs` holds the new page, import, backup and discard dialogs, and calls the ones of `changes.rs`.
- `src/master.rs` runs the story chat, an interactive CLI called the master in the code, in a per-series Desk outside the Git checkout. Keep Pi's
  provider config separate from the owner's global settings. Use `tess_code::PreviewTabs` for live
  pages. `save_proposal` saves one without the editor, through `Series::accept`. `take` copies a proposal to `Taken/` when the owner opens it, and `saved`
  removes it once its page is saved, unless the agent changed it in between. `carry` moves a file with its
  tab, and `own` notes files the app moved itself, so the watcher doesn't open them as new. Watch the Desk for proposals and Open.txt or Close.txt requests. Match the rules given to
  the agents to the folder names, validated page keys, the names of the buttons and the writer handoff. The working folder is
  separate storage, not a sandbox. Keep CLI permissions visible to the owner.
- `src/pinned.rs` puts the running chat left of the other places (`chat_beside`), with the same
  divider as the chat's own view (`Master::ratio`), where the page gets
  `page_width` and lays itself out narrow. The terminal keeps the id `master-terminal` in both spots, and
  only one of them shows in a frame. The pin is the file `.pinned-chat` in the app's folder.
- `src/permission.rs` asks the owner about what the agent changed in `Accepted/`, its copy of the series.
  `Master::wants` lists each page that differs from the series, and only `allow` saves or deletes one, after
  checking that the file still says what the owner saw. `Accepted.json` beside the Desk holds the pages as
  the app last wrote them. Change `Accepted/` only through `Master::bring`, which uses it to keep the agent's
  unanswered changes. `Series::accept` keeps the owner's unsaved text. Never drop either text.
- `src/layout.rs` has every setting of a book in one table, `settings`. The page, `Layout.txt` and its
  checks all come from it, so a new setting needs the field, its default, a line there and its use in
  `pdf.rs` or `epub.rs`.
- `src/book.rs` makes the chapters of a book from saved pages, as a small tree out of g1's Markdown.
  `src/pdf.rs` turns that into typst source, with all text as escaped strings, and runs `typst` in a
  private folder. `src/epub.rs` writes the EPUB and its ZIP file. Keep it valid for `epubcheck`.
- `src/art.rs` knows the files of pictures and models: their paths (`valid`), the Markdown of a picture (`Figure`,
  `markdown`), what belongs together (`companions`) and how a picture is made small (`compact`). Read them only with
  `art::read` or `art::file`, which refuse links and paths elsewhere. `Series::save_art` writes them, `Series::change`
  renames and deletes them like pages, and `settle` keeps both versions of one that two devices changed.
- `src/gallery.rs` has Art and the dialog that adds a picture. `document` makes a formatted page with its pictures, for
  every view of a page. `share_art` copies the art into `Accepted/` for the chat. Call it after any change of `Series::art`.
- `src/studio.rs` gives the agent of the chat the tools for models (`tess_code::models`), one `Studio` for each chat. The agent's
  program runs this app as `mcp SOCKET TOKEN`, and agy as `art TOOL FILE name=value…`. Everything the agent makes is in `Art/` of the
  Desk (`made` refuses other places), and the versions before it are in `Versions/`. A run on a saved model starts from its copy
  in `Accepted/` (`begin`). `launch` in `master.rs` lets every tool but `RUN` go without a question. For Pi, `permit` waits for
  `script_asked` in `gallery.rs`.
- The way of working is in `src/art-guide.md`, which `model_guide` gives with Code's guide of the tools, and in short in `RULES`.
  Keep it in step with the buttons and with `shapes.py`.
- `art_actions`, `save_draft` and `undo_draft` in `gallery.rs` are what the owner does with a file in `Art/`. `art::saved_as` says where it
  goes. A picture is saved with the model (`.blend`) or the drawing (`.svg`) it was made from, and `Series::save_art` removes
  the one of the picture it replaces. `art::settled` points a saved drawing to the saved models.
- A `Book` has the pictures that `Book::load` could read, and its notes name the others. `pdf::set` leaves out one that
  typst refuses. An export must not fail because of a picture.
- `src/export.rs` holds the book page, its threads and the agent's requests. `Master` reports
  `Layout.txt`, `Groups.txt` and `Export.txt` as `Ask`, and answers go to `Result.txt`.
- `src/agents.rs` handles page actions and the writer. A master brief skips the editor call. Keep Tess on
  `tess_agent::Strata::load_saved` with only the series lookup tool. One-shot CLI programs get a disposable copy
  of accepted pages, with the working text and instructions on stdin. That folder has a short name and nothing but the
  pages, since an AI that mistypes its path is refused the file. A remark of the AI comes between `<note>` tags,
  and `notes` takes it out of the page for `take_answer` to show.
- The check of a chapter is a job of its own after the writer's (`to_check`, `checked`, `Action::Check`), so the chapter
  is kept when the check fails. Its report goes to `Checks/` in the Desk, or to the feedback of a page. `CHECK` is its prompt.
- `src/models.rs` holds the model and effort of each role and provider (`Pick`), their menus, and lists
  the models on a thread with `tess_code::program_models`. `Pick::apply` adds the flags of a one-shot CLI.
  The story chat's program takes its own settings. Tests call `Models::sample`, so no program runs.
- `src/progress.rs` holds what an AI is doing (`Progress`), which the job's thread writes, and `news`, which
  reads the JSON lines of each CLI. `src/working.rs` shows it: the bar, the live page and the live feedback.
  Unknown lines are skipped, since the CLIs add kinds. The answer comes from the CLI's last line, never from
  the streamed pieces. agy takes its prompt only as `--print=<prompt>`, so it is limited to 128 KB.
- `src/series.rs` owns the repository lock, Markdown paths, recovery file, scoped commits and optional pushes.
  Validate all path components including recovered keys. Skip links. Keep unfinished drafts out of the index
  of references and out of Git history. Only the human accepts changes.
  `change` renames and deletes in one commit. It commits what the files hold first, so the history always
  has it, and puts everything back when a step fails.
  `sync` runs on a thread: it fetches, and pushes only when the remote has nothing new. Otherwise it returns
  true and `pull` merges on the window's thread, once no agent job runs, since it changes the pages.
  Git puts changes to different lines together. Where they conflict, their page is saved and ours becomes
  its draft. Never drop either text.
  `import` clones into a hidden folder and renames it when it has pages.
  Deleting a series moves it and its chat folder to the trash with `gio`, under the series lock.

Use the owner's words in the interface: story chat, page, save, backup. Keep words such as master, desk,
accept and origin out of it. Leave `width(0.)` off growing columns that hold wrapping text, which is then
measured one letter wide. The tests click through the app and check that it fits the smallest window in
every theme. Give a control an id and add it there when it could be cut off.
Never set `.id(..)` on a `text_field`: it then takes no typing or pasting. Use the id of its `TextField`.

Run `cargo test -p tess-fiction-writer` and `cargo build -p tess-fiction-writer`. Tests that need typst or
Blender pass without them, so have typst on the PATH when you change `pdf.rs` and Blender for art. With `FICTION_SEE=<folder>` they
write the books they make there, to look at. Tests use a fake server,
a stand-in CLI and a temporary local repository. Keep tests offline and never push. For installation,
build with `cargo xtask dev --pkg tess-fiction-writer --pkg tess-store` and use Discover in the VM.
Keep the package, desktop ID, icon and Store catalog entry in sync. The app is optional.

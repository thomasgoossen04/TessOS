---
name: tess-code
description: The Code app of the development plugin - coding agent CLIs side by side in terminals, a view of what each changed with diffs, previews and git, their files kept out of the repositories, a worktree for each agent, messages and merges between them, pages that agents show beside them (plugins), 3D models they make with Blender, and commands and agents on other devices. Use when using or changing anything in crates/code or pkg/tess-code.
---

# tess-code

What it does and why: `docs/code/index.md`. It is installed by the
[development plugin](../tess-plugins/SKILL.md), whose `pkg/tess-dev/hyprland.lua` has Super+C.

## Modules

- `src/main.rs` starts `tess_code::run` in `src/lib.rs`, which owns the commands and window startup.
  The library exports program lookup, agy rules, terminal options and `plugin.rs`'s `PreviewTabs`, whose app draws the tabs itself,
  for [Fiction Writer](../tess-fiction-writer/SKILL.md). Test both apps when changing them.

- `src/kind.rs`: the programs. `Kind::command` has each one's flags for folders, tools and resuming.
  `Kind::Own` is a program the owner added; `Own` in `Settings` has its command.
- `src/about.rs`: asks the programs for their models and what is left of the owner's plan, and reads the
  answers. `Code::model_choice` and `Code::usage` in `view.rs` show them.
  Fiction Writer lists models through `program_models`, with the efforts Codex names for each.
- `src/project.rs`: `Project`, `Store` (everything under `~/.local/share/tessos/code`) and `Settings`.
- `src/files.rs`: linking the files for agents into checkouts, moving them out and back.
- `src/git.rs`: worktrees and merges.
- `src/work.rs`: what the Changes view shows and does, without a window: `read` a checkout into a
  `State`, `open` a file of a `Span`, `apply` an `Op`, and `unsaved` work.
- `src/changes.rs`: `Changes`, that view. It reads through `src/loaded.rs` on threads and changes
  nothing itself: `view.rs` takes its `Wish`es and runs them as jobs.
  Model previews use `model::PLUGIN.takes` and `ModelView::snapshot`. `work::model` reads only the selected side,
  with the old name for a rename and resources from the same revision.
- `src/sample.rs`: what it shows in a simulation.
- `src/team.rs`: `Team`, who there is and their messages, and `Office`, which answers on the socket.
  The Messages popup reads `Team::history` for one project. Record successful agent sends only,
  independently of inbox delivery and notices from Code.
- `src/devices.rs`: `Devices`, the connections to other devices through ssh, sending and getting work, and
  running a command. `src/away.rs`: an agent on one, its terminal and the copy of its work here.
  `src/setup.rs`: adding and removing one. The program there is [`tess-code-executor`](../tess-code-executor/SKILL.md),
  whose crate also has the messages, `mcp` (the team as tools) and how git is run.
- `src/pane.rs`: one open agent with the owner's `Shell` below it, and announcing messages in its prompt.
- `src/plugin.rs`: `Plugin` and `PLUGINS`, the open `Pages` of an agent, which `Team` holds, and `Beside`, which
  draws them. `src/preview.rs`: the first plugin, for HTML, Markdown and pictures.
- `src/model/`: the plugin for 3D models (`docs/code/models.md`). `mod.rs` answers agents (`Desk`) and keeps
  `Versions`; `blender.rs` runs `run.py` in Blender with a `Job`; `shapes.py` is what scripts import and
  `guide.md` what agents read about it all; `view.rs` is the page; `png.rs` writes the pictures for agents.
  `sheet.rs` makes pictures of SVG drawings: it puts plain SVG in the place of `<model>`, `<label>`, `<measure>`, `<scalebar>` and
  `<paper>`, and g1-doc paints that. `still::show` gives it a view with the `Place` of each part. `still.rs` makes pictures: `still.py` renders and writes the shape of each pixel, and `sketch/` draws from that
  (`lines.rs` finds lines, `hatch.rs` lays strokes, `pen.rs` puts them on paper, `mod.rs` has the styles). `making.rs`
  lists what Blender is busy with, for a page or another app to show and stop.
  Fiction Writer uses all of this through `tess_code::models`, and serves the tools itself with `mcp::serve` and an `Offer`
  without the team. It sets `Desk::packs`, so that models hold the files they use.
  Reading and drawing a `Scene`, and the `Stage` to turn it on, are in [`tess_preview::model`](../tess-preview/SKILL.md).
- `src/tidy.rs`: `survey` measures build folders and worktrees of closed agents, `clean` and `empty` delete
  them. `Code::poll_survey` has when.
- `src/strip.rs`: where the columns are.
- `src/keys.rs`: `Shortcuts`, the keys the owner can change; `ACTIONS` in `view.rs` has the same order.
- `src/view.rs`: `Code`, the window. Without a `System` it is a simulation.

## Invariants

- A draft holds announcements back until it is sent, erased or gone from the screen. When
  `Pane::check_draft` can't tell, it stays a draft: Enter would send what the owner hasn't finished.
- Enter is only sent after the announcement's mark shows on the screen. Anything else can answer a
  permission dialog for the owner.
- Nothing that isn't merged is deleted: `git::remove_worktree` checks for changes and commits first. Only
  `Store::discard` skips that, after the owner's answer to a question that names the work.
- `tidy::empty` deletes only what git ignores as a whole, asked again right before, and never what a program
  has open. It moves the folder into git's own first, so a build that starts meanwhile isn't broken.
- Leftovers are removed only in a job: worktrees are made by jobs, before their agent is in the project, and
  would look like leftovers.
- The app replaces only links that point into its own store, never a file.
- The checkouts of a repository share `.git/info/exclude`, so `files::link` takes all of them and
  excludes what is linked in any.
- The first agent of a project is the boss and works in the folders themselves; `Store::places` and
  `Team` both go by the order of the agents.
- Folders change only while there is at most one agent, and one job runs at a time.
- OpenCode runs with `--standalone`: its shared server would give all agents one agent's tools.
- Git runs only through `git::command`, which takes no optional locks. The app looks at every checkout
  every few seconds, and a lock would make the agent's own git commands there fail.
- Whatever changes a checkout runs in `Office::alone`, so that it never overlaps with an agent's merge.
- Files for agents that were moved out are staged as removed while a hidden link has their place. A commit
  must not `git add` such a file (`Change::unstaged` is false for it), or it would commit the link.
- Only a click on **Push** pushes. No test does: `work::push` is tested for its arguments.
- `on_close` answers `false` while it looks for unsaved work, and the window closes with `Cx::close`. A
  second request while git doesn't answer closes at once.
- Antigravity receives its persistent team rules through `--add-dir` pointing at a per-agent plugin
  directory under `agents/<name>/.agents/plugins/tess-code/rules/AGENTS.md` (outside the
  repositories), and uses the `tess-code` shell commands.
- `Office::answer` finds an agent by its token and its device together, so that a device speaks only for the
  agents on it. Merging and using devices are refused to those.
- `run_on_device` is never allowed ahead in `Kind::command`: the program asks the owner.
- The worktrees here of an agent on a device are copies that `transfer::mirror` overwrites. Get its latest
  work with `away::bring` before a merge or closing it, and outside `Office::alone`, since it can take long.
- Files for pages are in `System::pages`, which `lib.rs` deletes at both ends of a run. `Code::forget_pages`
  deletes those of one agent when it closes or starts a new conversation. Nothing else may be put there.
- Claude Code gets that folder as rules for `Read` and `Edit`: with `--add-dir` it asks at each start whether to
  trust it.
- A run of a script saves to a file beside the model and moves it over the model at the end, so a script that fails
  changes nothing. It is refused when the owner saved the model meanwhile, and `Versions::undo` when anybody
  changed it since the last run.
- Blender runs with `--factory-startup --disable-autoexec`: a `.blend` can hold scripts that start by themselves.
- `Pane::mention` counts as a draft, and is refused while an announcement waits for its Enter.
- `Question` also goes between this program and the executor: see `PROTOCOL` in its skill.

- An agent's kind in `project.conf` that nothing knows is a `Kind::Own` without an `Own`. It stays in
  the project with an error, since dropping it would lose track of its worktrees.
- `Settings::name`, `resumes` and `program` answer for every kind; `Kind::name` and `Kind::find` know only
  the built-in ones.

## A new plugin

A plugin shows one kind of file beside an agent. It is a module with a `Plugin` that is added to `PLUGINS`; the
switch, the tools, the tabs and what agents are told about it follow from that.

- `takes` says which files are its own, by their name. The first plugin that takes a file gets it.
- `check` reads the file on the thread that answers the agent. Its text is all the agent learns about how the
  page turned out, so say what is wrong with the file.
- `open` makes a `Viewer`, which is drawn in every frame. It notices changes of the file itself and reads on a
  thread, as `Preview::follow` does with `Loaded`, and keeps what the owner did, such as where they scrolled.
- `hint` tells agents what works in such a file.

## Changing the models

`shapes.py` and the table in `guide.md` have to agree, and so do the tools in `mcp.rs`, the commands in `lib.rs`
and `guide.md`. The studio in `crates/preview/src/model/draw.rs` lights metal by what it mirrors; a test turns steel around to see that it
stands out from the backdrop. `a_model_is_made_changed_and_exported` needs Blender and passes without doing
anything where it isn't installed.

Lengths in `sketch/` are in pixels of a picture of 2600×1840 and go through `Shape::pixels`, so that a draft looks like
the final one. Chance comes from the seed and the place alone, never from a thread, or the same picture would
come out differently. Nothing there may fit one model: take directions and light from `Shape`. After a change look at a model
with large planes and one with round parts, in each style:

```sh
TESS_CODE_MODEL=ship.blend TESS_CODE_SEE=/tmp/see TESS_CODE_STYLES=ink,pencil,wash TESS_CODE_STILL="from=-35 20,size=1600x1100" \
    cargo test --release -p tess-code pictures_to_look_at -- --ignored --nocapture
```

## Changing it

`cargo test -p tess-code` and `cargo run -p tess-code -- --simulate`. The tests use repositories in a
temporary folder. `cargo run -p tess-code` runs it for real, on any machine with one of the programs, and
`crates/code/install.sh` installs it there for one user.

The programs change their flags. After changing `kind.rs`, or when one stops working, run this in a
folder that the installed programs trust. It starts each one for some seconds without asking a model
anything, and fails with the screen of one that doesn't start the tools or show a pasted line, which
includes one that opens with a dialog, to sign in or to update:

```sh
TESS_CODE_TRY=$PWD cargo test -p tess-code installed_programs -- --ignored
```

What they say about models and usage changes too: `cargo test -p tess-code installed_programs_answer --
--ignored --nocapture` shows what `about.rs` reads from each.

Set `TESS_CODE_PROGRAM` to a command to try one of the owner's too. A script that waits for its model or for you
fails with its screen.

A program with tools or flags worth knowing is a `Kind` with them, and an optional dependency in `pkg/tess-code/PKGBUILD` if
Arch has it.

What the owner reads is wrapped for translation, by the rules in the `new-app` skill. Text that agents
receive (`team.rs`, `devices.rs`, the model tools, plugin hints and checks, messages posted to a
pane) and the command line stay English.

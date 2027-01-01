# Code

`tess-code` runs coding agents side by side. It opens with Super+C and comes with the
[development plugin](../plugins/dev.md). The agents are the command line programs themselves, each in
a terminal: Claude Code, Codex, Antigravity, OpenCode, and [any other](#your-own-programs) you add. The app
gives them their files, a place to work and a way to reach each other. It offers the programs that are
installed.

## Projects

A project is one or more folders, such as an app and the library it is developed with. The first
folder is where agents start; they also get the others. **Choose** opens the desktop's own
dialog for a folder, which is [Files](../files/index.md) on TessOS; without a desktop portal the path is
typed. Folders can be added and removed under
**Folders and files** while the project has at most one agent.

A project's agents are columns in a strip that scrolls sideways when they don't all fit:

| First keys | What they do |
|------|--------------|
| Ctrl+Right, Ctrl+Left | Go to the next or previous agent, round at the ends |
| Ctrl+PageDown, Ctrl+PageUp | The same |
| Alt+Right, Alt+Left | Make the column wider or narrower; its edge can also be dragged |
| Ctrl+` | Show or hide the agent's [terminal](#a-terminal-for-each-agent) |
| Ctrl+Shift+G | Go to the [changes](#changes) and back |

Many desktops use some of these themselves, and then they never reach the app. Each can be changed
under **Settings**, **Shortcuts**: press **Change** and then the new keys, with Ctrl, Alt or Super, or a
function key. When nothing happens, the desktop has those too.

The programs don't get these keys. Closing the window stops the agents on this computer. Opening the project again
brings back the columns and goes on with each conversation, using the program's own way to resume.
Codex and Antigravity resume the last conversation of the folder they run in. With
[Keep conversations](#settings) off, each agent starts a new one instead.

**Agents** and **Changes** at the top switch between the columns and [what they changed](#changes);
Ctrl+Shift+G does the same. **New agent** adds one, and the folder icon opens **Folders and files**.

### The model of an agent

Beside each program that can be started is a list of its models. The agent starts with the chosen one each
time, also when its conversation goes on, and it replaces a `--model` in the program's
[arguments](#settings). **Default model** leaves the choice to the program. The programs name their models
themselves, on this computer also for a device; Claude Code can't, so it has the names that stand for the
latest Fable, Opus, Sonnet and Haiku. Your own programs have no list.

### A terminal for each agent

The terminal icon above a column, or Ctrl+` for the focused one, opens your own shell below the agent. It
starts in the project's first folder as that agent has it, so in its worktree, which makes it the place
to run what the agent built. Hiding it leaves it running. It ends with `exit`, with its close button, or
when the agent or the app closes.

### Closing with work left open

Before an agent or the app closes, the app looks for work that is easy to forget and asks if there is
any: files that aren't committed, a program that runs in a terminal, and for an agent also commits that
aren't merged. Closing deletes none of that work; it stays in the folder or worktree, and only programs
end. The question comes when the window is asked to close, as Super+Q does. A logout doesn't wait for it.

## Files for agents

`AGENTS.md`, `CLAUDE.md`, skills and the like stay out of the repositories. The app keeps them for
each folder in `~/.local/share/tessos/code/projects/PROJECT/files/FOLDER`, laid out as they would be
at the top of the repository, and links them into the folder and every worktree of it. The links are
in the repository's `.git/info/exclude`, so git doesn't see them. Links work the same for every
program, and a change an agent makes to a file is a change to the kept one.

- **One file serves all.** When only `AGENTS.md` is kept, it is also linked as `CLAUDE.md` and
  `GEMINI.md`, and `.agents` also as `.claude`. The other way round works too.
- **Moving them out.** Files for agents that are in the folder itself are listed under **Folders and
  files**, and one button moves them to the app. For those git tracks, the removal is staged and is
  yours to commit. Until then, new worktrees have the tracked ones.
- **A file of the folder's own wins.** The app never replaces one and says which are in the way. A
  folder such as `.claude` that is there already gets links inside it.
- Removing a project puts the files back.

## The boss and the others

The first agent works in the project's own folders, and alone it is an ordinary session. Every agent
after it gets a git worktree of each repository in the project, on a branch `code/NAME`, so that they
don't get in each other's way. Folders that aren't repositories are shared.

With others beside it, the first agent is the boss: it hands out tasks and merges the others'
branches. It never starts agents; only the owner does. A merge takes only committed work, and a
conflict stays in the boss's folder for it to resolve.

Closing an agent removes its worktrees and branch if everything in them is merged, with all that was
built there. Otherwise they stay, and the app says why. The boss closes last.

## Plugins

A plugin lets agents open pages beside them, to work on something with you that is better seen than read. Each
project has its own, turned on under **Folders and files**. Agents that already run see the change after
they start again. The Code app's plugins are part of it, unlike the [plugins of TessOS](../plugins/index.md).

| Plugin | Shows |
|--------|-------|
| Preview | HTML with its CSS, Markdown, SVG and pictures, such as a design, a diagram or a plan |
| [Models](models.md) | 3D models that agents make with Blender in the background, to turn around and point at |

Ask for something to look at, or the agent decides that a page helps. The page is to the right of its terminal,
and the line between them can be dragged. It shows the file again when the file changes, or a picture or style
sheet it refers to, and stays where you scrolled. An agent has up to four pages, as tabs; a fifth closes
the oldest. Both you and the agent can close them.

- **Files only for showing** go in a folder in `$XDG_RUNTIME_DIR/tess-code-pages`, which the agent may write to
  without asking. It is deleted when the agent closes, starts a new conversation, or the app closes. For
  something to keep, ask the agent to put it in the project.
- **Files of the project** can be shown where they are, such as the website the agent works on.
- **The preview is no browser.** It runs no scripts and loads nothing from the network. The agent is told what a
  page lacks. The button beside the tabs opens the file in the desktop's own program, which does run them.
  Links to other files open as a page, and links to the web in the browser.

[Fiction Writer](../fiction-writer/index.md) shares Code’s terminal settings, program lookup and Preview pages.

Agents on [other devices](#other-devices) can't show pages, since their files are there.

## Disk space

**Folders and files** shows what a project takes on the disk that can go, with sizes:

| | Goes by itself | With its button |
|---|---|---|
| Worktrees of closed agents | Once their work is merged | Also before that, after a question, and the work is lost |
| Build folders, in the project's folder and in each worktree | When one is over the limit, no program uses it and nothing in it changed for ten minutes | When no program uses it |

A build folder is one with a name from the list under **Settings**, **Disk space**, that git ignores as a
whole. The list starts with `target`, Rust's, and can have others such as `node_modules`. The limit is
50 GB for each folder, and emptying large ones can be turned off. The app looks a minute after it opens
and then each half hour, at all projects. It deletes the whole folder, because it can't tell which files in
it a build still needs; the next build makes it again.

Files that agents make elsewhere, such as disks of virtual machines in `/var/tmp`, aren't found, and neither
are builds on [other devices](#other-devices).

## Changes

The Changes view has a tab for every agent, with the lines it added and removed, and one for each
repository below that when the project has several. The first tab is the project's own folder. The same
counts are above each agent's column and lead here.

| List | Shows |
|------|-------|
| All work | Everything an agent's worktree changed since its branch left the project's, committed or not. Agents commit as they go, so uncommitted changes alone would miss most of it. |
| Uncommitted, or Changes | What the last commit doesn't have |
| History | The commits, and the files of the one you choose |

A file is shown as a diff, inline or side by side, or whole as it was before and after. HTML, Markdown,
SVG and pictures also have a preview of both versions, with the pictures and style sheets of that
version from the repository. It runs no scripts and loads nothing from the network. The text view reads up to 6 MiB per file.

**Preview** opens 3D models even when the Models plugin is off. Drag to turn, scroll to zoom, or
click a part to see its name and material. Use **Before** and **After** inside the preview to
compare revisions. Added and deleted files open on the side that exists. GLB, glTF, OBJ, STL and
PLY use the model reader in [Preview](../preview/index.md), with buffers, materials and textures
from the same revision. Each file can be up to 512 MiB. Blender opens BLEND and FBX files.
For a committed Blender or FBX model, pack textures into the file so they travel with it.

| In the project's folder | |
|------|--------------|
| Commit | The checked files, with all of their changes. What is staged of others stays staged. |
| Discard | Puts files back as in the last commit and deletes new ones, after a question |
| Branch menu | Switches, creates and deletes branches. A branch on a server is switched to as one of your own. |
| Merge | Merges any branch into this one |
| Fetch, Pull, Push | Only you push; the app never does it by itself |

An agent's worktree stays on its branch `code/NAME`, since merging and closing it go by that name. It can
be committed to as well, and has **Merge into** the project's branch and **Update from** it. Merging
takes only committed work, as it does for the boss.

When an agent runs in the folder whose files would change, the app asks first. A merge with conflicts
stays open: the files in conflict are marked, and you can ask the agent that works there to resolve
them, mark them as resolved yourself, or abort the merge.

Git never asks for a password here, so a server needs an SSH agent or a credential helper.

## Other devices

Agents can use your other computers with Linux, macOS or Windows, such as a Mac to test on. A device is
added under **Settings**, **Devices**, with a name and the address you give to `ssh`. It asks for your
password if ssh does, and then installs a [small program](../code-executor/index.md) there and a key that can
only start that program. A device with the same system gets the program itself; others build it, which
needs Rust there. All of them need git.

ssh has to know the device already, so connect to it once yourself. On Windows its SSH server has to
be turned on, and someone has to be logged in, because the program runs on their desktop.

Each project chooses its devices under **Folders and files**; at first it may use none. An agent can do on
a device what the user of the address can, so a user without administrator rights is best.

**Run something there.** With `run_on_device` any agent on this computer runs a command, such as
`cargo test`, on a copy of its files as they are, committed or not. It needs no program for agents there.
What git ignores isn't sent and stays between runs, so builds are quick after the first. The agent
gets the exit code and the output. Its program asks you before each command, as it does for its own.

**Work there.** **New agent** also lists the programs on the project's devices. Such an agent runs on
the device, with your sign-in there, and otherwise is like any other: its terminal, messages and
changes are here, and the boss merges its branch.

- Its worktree here is a copy, brought up to date every few seconds, so the Changes view shows its work
  and offers only to merge it.
- When the connection breaks it goes on, and its column connects again. It also goes on when the app
  closes. Closing the agent ends it and removes its folders there, once all of its work is here.
- It gets the files for agents when it starts, and what it changes in them stays there.
- It can't merge or use devices itself. The first agent of a project is always on this computer.

Large files of git LFS and the contents of submodules aren't sent.

`tess-code add-device NAME ADDRESS`, `update-device NAME` and `remove-device NAME` do the same as the
buttons. Update a device after the app was updated; its agents stop for it and are started again from
their columns.

## How agents reach each other

Click **Messages** beside **Agents** and **Changes** to see who sent what to whom in this
project. The popup updates as messages arrive, newest first. It keeps the last 200 messages
in memory until you quit Code. Opening it leaves each agent’s inbox alone.

| Tool | Command | What it does |
|------|---------|--------------|
| `list_agents` | `tess-code agents` | Shows the project's agents and which is the boss |
| `send_message` | `tess-code send NAME TEXT` | Leaves a message for another agent |
| `read_messages` | `tess-code inbox` | Reads the messages that came in, each once |
| `merge_agent` | `tess-code merge NAME` | Merges an agent's work; only the boss can |
| `list_devices` | `tess-code devices` | Shows the [devices](#other-devices) the project may use |
| `run_on_device` | `tess-code run DEVICE COMMAND` | Runs a command on one of them |
| `open_page` | `tess-code open-page FILE` | Shows a file as a [page](#plugins) beside the agent |
| `close_page` | `tess-code close-page [FILE]` | Closes that page, or all of the agent's |
| `model_…` | `tess-code model-…` | Makes and changes [3D models](models.md#tools) |

Claude Code, Codex and OpenCode take the tools for one session, from `tess-code mcp`, a server for the
[Model Context Protocol](https://modelcontextprotocol.io), which is JSON-RPC over the standard
streams. It also tells them their part in the team. Antigravity receives its part in the team as a
persistent rule through a per-agent plugin directory outside the repositories and uses the
`tess-code` commands; your own programs use the commands too and get their part as a message.

A message waits in the app, which announces it in the reader's prompt with a line of text and Enter.
It presses Enter only after the line shows on the screen, because in a dialog Enter would allow
something the owner was asked about. It also waits while something you typed is still in that prompt;
**Show message** announces it anyway.

The tools and commands reach the app over a socket in `$XDG_RUNTIME_DIR`. A token names the agent
that asks, so that a message has the right sender. It is no protection between agents, which all run
as the owner.

## Usage

**Usage**, above **Settings**, shows what is left of your plan with each installed program and when it is full
again. The app asks the programs themselves, which uses nothing of the plan: `/usage` of Claude Code, the
app server of Codex and `agy usage`. It asks again every two minutes while the page is open, and with the
button beside the title. The numbers are for the account a program is signed in with on this computer;
another device can have another. OpenCode has no plan of its own and can't tell.

## Settings

The width of new columns, the text size, whether agents keep their conversations when the app closes,
which [build folders](#disk-space) are deleted, the shortcuts, and extra arguments for each program, such as `--model`.
They are in `~/.config/tessos/code.conf`. Running terminals follow the theme within
a few seconds. A program that picks its own colors, instead of the terminal's, keeps them unless it follows
the terminal's light or dark.

### Your own programs

Any agent that runs in a terminal can be added under **Your own programs**. For
[pi](https://pi.dev) on a local model, started by a script `qwen`:

| Field | Example | What it is |
|-------|---------|------------|
| Name | `Qwen` | What its button says; its agents are called `qwen`, `qwen-2` and so on |
| Command | `qwen` | The program and its arguments, with spaces between them |
| To resume | `--continue` | Added to the command to go on with the last conversation of the folder it runs in |

The program is looked up in `PATH` and the folders that installers of agents use, or is a path, which can
start with `~/`. No shell reads the command, so quotes and aliases don't work in it: put anything longer
in a script. Without arguments to resume, each start is a new conversation.

The app doesn't know such a program's options, so it tells the agent about the project's other folders
and its part in the team in a message. Removing a program keeps its agents in their projects, and adding
one with the same name brings them back.

`tess-code --simulate` shows sample projects and starts and changes nothing.

## On another system

`crates/code/install.sh` builds the app and installs it for one user in `~/.local`, without root, with
an entry for the launcher. Running it again updates it, and `--uninstall` removes it and keeps the
projects. It needs Rust, git and `libghostty-vt`. Where TessOS's `theme.conf` is
missing, the theme is chosen under **Settings**.

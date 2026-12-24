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

Many desktops use some of these themselves, and then they never reach the app. Each can be changed
under **Settings**, **Shortcuts**: press **Change** and then the new keys, with Ctrl, Alt or Super, or a
function key. When nothing happens, the desktop has those too.

The programs don't get these keys. Closing the window stops the agents. Opening the project again
brings back the columns and goes on with each conversation, using the program's own way to resume.
Codex and Antigravity resume the last conversation of the folder they run in.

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

Closing an agent removes its worktrees and branch if everything in them is merged. Otherwise they
stay, and the app says where. The boss closes last.

## How agents reach each other

| Tool | Command | What it does |
|------|---------|--------------|
| `list_agents` | `tess-code agents` | Shows the project's agents and which is the boss |
| `send_message` | `tess-code send NAME TEXT` | Leaves a message for another agent |
| `read_messages` | `tess-code inbox` | Reads the messages that came in, each once |
| `merge_agent` | `tess-code merge NAME` | Merges an agent's work; only the boss can |

Claude Code, Codex and OpenCode take the tools for one session, from `tess-code mcp`, a server for the
[Model Context Protocol](https://modelcontextprotocol.io), which is JSON-RPC over the standard
streams. It also tells them their part in the team. Antigravity receives its part in the team as a
persistent rule through a per-agent plugin directory outside the repositories and uses the
`tess-code` commands; your own programs use the commands too and get their part as a message.

A message waits in the app, which announces it in the reader's prompt with a line of text and Enter.
It presses Enter only after the line shows on the screen, because in a dialog Enter would allow
something the owner was asked about. It also waits while the owner has typed something in that prompt;
**Show message** announces it anyway.

The tools and commands reach the app over a socket in `$XDG_RUNTIME_DIR`. A token names the agent
that asks, so that a message has the right sender. It is no protection between agents, which all run
as the owner.

## Settings

The width of new columns, the text size, the shortcuts, and extra arguments for each program, such as `--model`.
They are in `~/.config/tessos/code.conf`. Terminals take the colors of the theme when they start.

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

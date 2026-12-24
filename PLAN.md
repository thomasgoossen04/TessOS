# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Changes view in Code
Owners follow what each agent does without leaving Code. A project gets two views, Agents and
Changes, and Changes has a tab for each checkout: the project's folders and every agent's worktrees.
- **Done when:** `cargo run -p tess-code` shows the changed files of each agent, uncommitted or all
  since its branch began, as an inline or side-by-side diff, as the file before and after, and as a
  preview of HTML, Markdown, SVG and pictures; long files scroll smoothly.

### Git operations in Code
- **Done when:** in the Changes view the owner can commit chosen files, discard changes, switch,
  create and delete branches, merge any branch into the checkout, and bring an agent up to date with
  the project's branch. Nothing uncommitted is lost without a question first. Tests cover each on
  temporary repositories.
- **Needs:** Changes view in Code.

### History, remotes and conflicts in Code
- **Done when:** the Changes view lists commits with their files, fetches, pulls and pushes, and shows
  the files in conflict with a way to abort the merge or ask the boss to resolve them.
- **Needs:** Git operations in Code.

### Switch between Hyprland and Tess Compositor from Settings
Build an experimental Rust compositor (`tess-compositor`) on Smithay so owners can try a more
integrated desktop while keeping Hyprland as the stable default and recovery option.
- **Done when:** in the VM, Settings warns that apps will close and lets the owner cancel or
  switch either way by restarting the graphical session without rebooting. Both sessions share
  themes, display settings, shortcuts and floating, tiling and scrolling layouts. Supported apps
  restore their sessions. If Tess Compositor fails to start, the greeter offers Hyprland without
  a restart loop, including after automatic login. Compare idle memory (PSS) and frame times
  under the same workload on both compositors.

## Blocked

### Publish the first release from GitHub
The [workflows](docs/repo/releasing.md) need keys and environments that only the human can make.
- Follow "Setting it up" in `docs/repo/releasing.md`, push, and run Nightly and then Release.
- **Done when:** the ISO creator from the release makes both ISOs, and a system installed from each
  updates from its channel with `sudo pacman -Syu`.

## Later

- Share the bar, dock and popups through the `tess-bar` library so the desktop simulator renders
  the same controls as the installed desktop.
- Add `claude -p`, `agy -p`, Codex and hosted OpenAI-compatible endpoints to `tess-agent` under
  the same snapshot and approval rules. Add sign-in and owner-only API key storage to the wizard
  and redact secrets before sending data to cloud providers. After reboot, verify "install htop"
  through two providers in the VM.
- Theme popular apps through their own theme files: VS Code, Zed, btop, Obsidian and
  Chromium's color policy. Colors only, a theme the owner chose wins, and each has a switch in Settings.
- Add standalone apps for viewing images, reading text files and doing calculations.
- Add desktop widgets for the calendar, weather, media playback, system stats and sticky notes.
- Search Pexels for video wallpapers from Settings, with the owner's own free key. Its API terms rule
  out wallpaper apps, so it needs Pexels' written approval for an operating system's picker first.
- Show the Epic, GOG and Amazon games an owner has in `tess-proton`, and install them from there.
- Play Wallpaper Engine's wallpapers for owners who have it on Steam, through
  [linux-wallpaperengine](https://github.com/Almamu/linux-wallpaperengine).
- `tess fix`: the AI from a TTY when the graphical session is broken. See [`g1-tui`](docs/g1-wishlist.md#g1-tui).
- A safe-mode boot entry that starts a clean session.
- Exporting the system (packages, configs, notes) to reproduce it on another machine.
- Printing: CUPS, finding printers on the network and a Settings page.
- Installing beside another system or in free space instead of on a whole disk.
- Support hibernation.
- Automated install tests in QEMU for full, partial and no encryption. Cover normal and snapshot
  boots, including a non-US keyboard at unlock.
- Run `cargo xtask check` on GitHub for each push.
- A window for `tess-creator` on Windows and macOS, once g1 opens windows there.

## Open questions

# Desktop setup

`tess-setup` opens full screen at the owner’s first Hyprland login and comes back until it is
finished. It helps them choose a desktop and applications, then records those choices in the system
notes.

## Try it

Run `cargo run -p tess-setup -- --simulate` on a development machine. Simulation keeps its state
in memory and uses local sample replies. Try asking about photos and music and checking one
suggestion. On the confirmation screen, enter `wrong` to try a failed password, then any other
nonempty sample password to finish. Use a made-up password. ImageMagick, libwebp and librsvg supply the
build tools and codecs for the wallpaper previews.

## Choose a desktop

Where [a model runs on this computer](../strata/index.md), setup opens on **Your model**: how much of
the model is downloaded, and the service's console output. The service downloads it, so closing
setup or **Continue while it downloads** leaves it running. The step stays first in the list, and
**More apps** says when the model is not ready to answer.

1. **Appearance** starts with the installation theme. Pick a base, light or dark mode and a seed
   color. Enter a hex seed like `#607ccb` for a custom palette and give it a name to save a copy.
   The wizard previews the result as you edit.
2. **Wallpaper** offers the [18 backgrounds](../wallpapers.md). Selecting a preset updates its
   matching wallpaper. Choose independently here or enter the absolute path to your own PNG or
   JPEG. Personal pictures are referenced by path. Keep the file in place. If it disappears,
   the gallery selection supplies the background at login.
3. **Windows** offers overlapping floating windows, automatic tiling and horizontal scrolling.
   **Floating** is selected by default and previews [title bars](../titlebars/index.md) on a sample terminal.
   Hover over the buttons to see their highlights. **As theme** follows the desktop, a named
   preset changes only the bar, and **Off** leaves the terminal without a bar.
   Use Super and the arrow keys to move focus. Super with a left or right drag moves or resizes.
4. **Browser** installs Firefox, Chromium or Falkon and associates web links and HTML files.
   Decide later leaves browser settings alone.
5. **More apps** sends questions and up to eight previous exchanges to the configured
   [Strata server](../agent/index.md#connection-settings). Avoid sharing secrets. Select the
   suggestions you want. Adding Arch package names directly also works without a server.
6. **Bash** starts with Oh My Bash off. Search by name or page through all 83 themes.
   Choose **random** to pick a style at shell startup. **Use system theme colors**
   updates the samples with the palette from Appearance and applies it to the prompt at setup.
   Turn it off to keep the theme’s color choices.
7. **Review** shows the desktop and selected apps. Choose **Review and apply** to see the
   packages and versions pacman resolves, including dependencies. Cancel to change your choices.
   Enter your account password in the masked field and choose **Authenticate and apply**.
   Setup checks the package list again, takes a Snapper root snapshot and runs pacman using
   its default answers. The root snapshot excludes your home folder.

Setup passes the password to sudo through a pipe for the snapshot, packages and disk unlock theme.
The field clears on submission or cancellation.

An install page then shows a progress bar, which follows pacman's downloads and installations, and
the console output behind **Console output**. The output is also in
`~/.local/state/tessos/setup.log`. If a step fails, the page keeps the output and earlier changes
may remain. **Back to review** tries again.

## Bash prompt

The colored samples show example paths and shell information. The actual layout depends on terminal
width, fonts, Git status and installed tools. Themes with fixed terminal colors use the
terminal’s palette. Setup disables the public IP lookup in **hawaii50**.

Selecting a prompt adds `oh-my-bash` to the pacman transaction. Setup adds one line to
`~/.bashrc` to load `~/.config/tessos/prompt.bash` in interactive shells. Open a new
terminal with Super + Enter to see the result. Reapplying setup updates the colors for
the chosen desktop theme. Selecting **Off** removes the generated prompt file. The
startup line stays inactive and the package remains installed.

## Disk unlock

The installer and **Authenticate and apply** run `tess-boot-theme` with the selected appearance.
The next normal boot shows the TessOS logo and wordmark in the theme's colors, with a different
border pattern for each preset. The password field shows up to 30 dots. Typing continues beyond
that limit. The keyboard uses the US layout.

The helper renders the logo, panel and prompt with librsvg, writes the Plymouth theme under
`/usr/share/plymouth/themes/tessos` and runs `mkinitcpio -P`. This makes the theme available
before the encrypted home directory opens. The prompt is shared by everyone on the machine.

## Resume or revisit

The wizard saves choices and conversation history to `~/.local/state/tessos/setup.json`.
Closing before completion opens setup again where it was. The login's `tess-setup --startup` waits
for the window and starts another until setup is complete. It gives up after three failures in a
row, each within seconds, so a broken setup does not loop; the next login tries again. A package
transaction that is running when the window closes runs to its end. After completion the startup hook
uses `completed.json` to restore the background with swaybg. Run `tess-setup` to revisit your
choices. Unchecking a package leaves installed software in place.

The owner’s theme and Hyprland settings live in `~/.config/tessos/theme.conf` and
`~/.config/tessos/desktop.lua`. Named copies go under `~/.config/tessos/themes/`.
The theme supplies the colors of the TessOS interfaces and window borders, and of
[GTK, Qt and the terminal](../ui/index.md#the-desktop-theme). Layout rules apply to
new windows. The [system notes](../architecture.md#the-systems-notes) live in
`~/.local/share/tessos/system/`. Setup maintains `customization/setup.md` and
`software/setup.md` and keeps chat history out of the notes.

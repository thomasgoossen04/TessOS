# Desktop setup

`tess-setup` opens full screen at the owner’s first Hyprland login and comes back until it is
finished. It helps them choose a desktop and applications, then records those choices in the system
notes.

Applying the choices takes sudo. An account outside `wheel` therefore gets the default desktop at its
first login instead of the wizard, and changes it in [Settings](../settings/index.md).

## Try it

Run `cargo run -p tess-setup -- --simulate` on a development machine. Simulation keeps its state
in memory and makes no system changes. On the confirmation screen, enter `wrong` to try a failed
password, then any other nonempty sample password to finish. Use a made-up password. ImageMagick,
libwebp and librsvg supply the build tools and codecs for the wallpaper previews.

## Choose a desktop

1. **Appearance** starts with the installation theme. Pick a base, light or dark mode, one of
   25 palettes or the theme's own colors, and an accent. In the theme's own colors, a hex accent like
   `#607ccb` recolors it. Name the theme to save a copy of it.
   The wizard previews the result as you edit.
2. **Wallpaper** offers the [18 backgrounds](../wallpapers.md). Selecting a preset updates its
   matching wallpaper. Choose independently here or enter the absolute path to your own PNG or
   JPEG. Personal pictures are referenced by path. Keep the file in place. If it disappears,
   the gallery selection supplies the background at login.
3. **Windows** offers overlapping floating windows, automatic tiling and horizontal scrolling.
   **Floating** is selected by default and previews [title bars](../titlebars/index.md) on a sample terminal.
   Hover over the buttons to see their highlights. **As theme** follows the desktop, a named
   preset changes only the bar, and **Off** leaves the terminal without a bar.
   **Buttons** puts the window buttons on the left or right in any style.
   Use Super and the arrow keys to move focus. Super with a left or right drag moves or resizes.
4. **Bars** enables or disables the [bar and taskbar](../bar/index.md). Pick a preset (**Top bar +
   bottom dock**, **Bottom taskbar**, **Top bar only**, or **Off**) or toggle the bar and taskbar
   independently, choose their screen edge, and choose between a floating dock or open windows
   inside the bar. Below that, each monitor can get a preset of [OLED protection](../oled/index.md).
   Without a choice a monitor keeps what it has, so running setup again leaves changes made in
   Settings alone.
5. **Browser** installs Firefox, Chromium or Falkon and associates web links and HTML files.
   Decide later leaves browser settings alone. Firefox comes with the [plugin](../firefox/index.md)
   that gives it the theme, which the Plugins page can leave out.
6. **More apps** adds Arch repository, multilib or [AUR](../aur/index.md) packages by name.
   Uncheck any package to remove it. AUR packages are checked with `tess-aur` before preview
   and built through `/usr/local/bin/yay`; packages listed as compromised are blocked so they can
   be inspected manually in a terminal.
7. **Plugins** offers [bigger extras](../plugins/index.md) such as coding agents with a
   complete editor, or virtual machines. Their packages join the others, and setup turns them on.
8. **Bash** starts with Oh My Bash off. Search by name or page through all 83 themes.
   Choose **random** to pick a style at shell startup. **Use system theme colors**
   updates the samples with the palette from Appearance and applies it to the prompt at setup.
   Turn it off to keep the theme’s color choices.
9. **Review** shows the desktop and selected apps. Choose **Review and apply** to see the
   packages and versions pacman resolves, including dependencies, and any AUR packages. Cancel to
   change your choices. Enter your account password in the masked field and choose **Authenticate
   and apply**. Setup checks the package list again, takes a Snapper root snapshot, runs pacman
   for repository packages and runs `/usr/local/bin/yay` for AUR packages using their default
   answers. The root snapshot excludes your home folder.

Setup passes the password to sudo through a pipe for the snapshot, packages and disk unlock theme,
and to the sudo that yay runs for AUR packages, as the [App Store](../store/index.md) does.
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
the chosen desktop theme, and so does changing the theme in Settings. Selecting **Off** removes the
generated prompt file. The
startup line stays inactive and the package remains installed.

## Disk unlock

The installer and **Authenticate and apply** run `tess-boot-theme` with the selected appearance.
The helper writes the machine-wide appearance to `/etc/tessos/boot-theme.conf`, renders the
Plymouth assets under `/usr/share/plymouth/themes/tessos` and runs `mkinitcpio -P`.

With [partial encryption](../installer/index.md#encryption), the `tess-unlock` hook runs before
Arch's `encrypt` hook. A live g1-uic card uses the selected theme, mode and accent. g1-boot
draws it directly on the display and reads the XKB layout and variant configured in
`/etc/vconsole.conf`. Enter submits the masked passphrase to `cryptsetup` through stdin.
A rejected passphrase clears the field and allows another attempt.

Esc, a missing display or an unavailable layout returns control to the console prompt.
That prompt uses the console keymap. When the graphical prompt opens the volume,
`encrypt` sees the existing mapping and skips its prompt.

On a system that starts with systemd-boot, `tess-unlock` first has the TPM open the volume, or asks
for its PIN: [Secure Boot and the TPM](boot.md).

Full encryption uses GRUB followed by Plymouth. Unencrypted installations show the
Plymouth splash without a disk prompt.

## Resume or revisit

The wizard saves choices to `~/.local/state/tessos/setup.json`.
Closing before completion opens setup again where it was. The login's `tess-setup --startup` waits
for the window and starts another until setup is complete. It gives up after three failures in a
row, each within seconds, so a broken setup does not loop; the next login tries again. A package
transaction that is running when the window closes runs to its end. The startup hook also starts
[`tess-wallpaper`](../wallpaper/index.md), before and after completion. Run `tess-setup` to revisit
your choices. A wallpaper picked in Settings since then stays unless you choose another in setup. Unchecking a package leaves installed software in place.

The owner’s theme, bar and Hyprland settings live in `~/.config/tessos/theme.conf`,
`~/.config/tessos/bar.conf`, `~/.config/tessos/shell.conf`, `~/.config/tessos/wallpaper.conf` and `~/.config/tessos/desktop.lua`. Named copies go under `~/.config/tessos/themes/`.
The theme supplies the colors of the TessOS interfaces and window borders, and of
[GTK, Qt and the terminal](../ui/index.md#the-desktop-theme). Layout rules apply to
new windows. The [system notes](../architecture.md#the-systems-notes) live in
`~/.local/share/tessos/system/`. Setup maintains `customization/setup.md` and
`software/setup.md`.

# TessOS docs

How TessOS works and why. Every folder has an `index.md` like this one.

- [architecture.md](architecture.md): the design of TessOS and every decision made about it.
- [branding.md](branding.md): the logo, its colours and its files.
- [wallpapers.md](wallpapers.md) lists the desktop backgrounds, their themes and their sources.
- [wallpaper/](wallpaper/index.md): `tess-wallpaper`, which shows pictures, videos, live scenes and
  the wallpapers of [Wallpaper Engine](wallpaper/engine.md).
- [iso/](iso/index.md): the live ISO and the VM it is tested in.
- [creator/](creator/index.md): `tess-creator`, which makes the ISO of a release on any system.
- [packages/](packages/index.md): TessOS's pacman repository and its packages.
- [installer/](installer/index.md): `tess-installer` and the system it makes.
- [desktop/](desktop/index.md): sound, saved passwords, screen sharing, what opens files and
  [X11 programs on scaled monitors](desktop/x11.md).
- [setup/](setup/index.md) covers first-login desktop and application choices, and
  [Secure Boot and the TPM](setup/boot.md).
- [titlebars/](titlebars/index.md): title bars on floating windows, a Hyprland plugin.
- [compositor/](compositor/index.md): `tess-compositor`, an experimental compositor on Smithay.
- [auth/](auth/index.md): `tess-auth`, the password window for administrator rights, `sudo`, SSH and Git.
- [aur/](aur/index.md): `yay`, and `tess-aur`, its check for compromised packages.
- [models/](models/index.md): `tess-models`, the shared store of AI models.
- [strata/](strata/index.md): `tess-strata`, the model this computer serves, with llama.cpp or Strata.
- [agent/](agent/index.md) explains model sessions and package approvals.
- [chat/](chat/index.md): `tess-chat`, the Tess AI widget (`Super+T`).
- [cli/](cli/index.md): `tess`, which forks the apps and keeps the forks updated.
- [shell/](shell/index.md): `tess-shell`, the widget host.
- [bar/](bar/index.md): `tess-bar`, the modular bar and taskbar widget.
- [oled/](oled/index.md): what protects OLED monitors against burn-in.
- [search/](search/index.md): `tess-search`, the Spotlight search widget (`Alt+Space`).
- [clipboard/](clipboard/index.md): `tess-clipboard`, the clipboard history (`Super+V`).
- [switch/](switch/index.md): `tess-switch`, the window switcher (`Alt+Tab`).
- [clock/](clock/index.md): `tess-clock`, the clock widget.
- [notifications/](notifications/index.md) covers notification history, Do not disturb and media keys.
- [plugins/](plugins/index.md): plugins, the optional parts of TessOS, and how to make one.
- [firefox/](firefox/index.md): `tess-firefox`, the plugin that gives Firefox the theme.
- [proton/](proton/index.md): `tess-proton`, the plugin for Windows apps and games.
- [code/](code/index.md): `tess-code`, coding agents side by side, in the development plugin.
- [fiction-writer/](fiction-writer/index.md) covers directing chapters and worldbuilding with `tess-fiction-writer`.
- [code-executor/](code-executor/index.md): `tess-code-executor`, the Code app's program on other devices.
- [music/](music/index.md): `tess-music`, the plugin that shows what plays and controls it.
- [vault/](vault/index.md): `tess-vault`, the plugin for Bitwarden and Vaultwarden passwords.
- [vm/](vm/index.md): `tess-vm`, the virtual machine plugin.
- [settings/](settings/index.md): `tess-settings`, the system settings app.
- [store/](store/index.md): `tess-store`, the app store and shared package/update logic.
- [files/](files/index.md): `tess-files`, the file browser and the file picker of other apps.
- [preview/](preview/index.md): `tess-preview`, which shows files of many kinds and makes the file
  browser's previews.
- [gpu/](gpu/index.md): `tess-gpu`, which chooses the graphics card of each program on a computer
  with two.
- [disks/](disks/index.md): `tess-disks`, the disk manager.
- [appimage/](appimage/index.md): `tess-appimage`, which runs AppImage files or adds them to the apps.
- [snip/](snip/index.md): `tess-snip`, the snipping tool (`Super+S`).
- [tasks/](tasks/index.md): `tess-tasks`, the task manager and system monitor.
- [greeter/](greeter/index.md): `tess-greeter`, the login screen.
- [ui/](ui/index.md): `tess-ui`, what the apps' interfaces share.
- [translations/](translations/index.md): the interface in other languages.
- [g1-wishlist.md](g1-wishlist.md): larger changes to goosestack-1 that TessOS wants.
- [repo/](repo/index.md): how this repository works: layout, tooling, [releasing](repo/releasing.md).

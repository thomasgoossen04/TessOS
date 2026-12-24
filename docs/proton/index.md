# Windows apps and games

`tess-proton` is a [plugin](../plugins/index.md) that runs Windows programs with
[Proton](https://github.com/ValveSoftware/Proton), and comes with Steam. This page covers how it is
used and how it works.

## Using it

Open an `.exe` or `.msi` file, in [Files](../files/index.md) or with **Open a program** in *Windows
apps*, and choose:

- **Install** for an installer. Afterwards the app is in Spotlight, the start menu and the dock with
  its own name and icon. An installer that brings several programs has you pick the one to start.
- **Just run it** for a program that works as it is.

**Add a game folder** takes a game that came as a folder and finds its program. Games from Steam are
in Steam, which runs the Windows ones with Proton by itself.

The first program downloads Proton, which takes a few minutes and about 2.5 GB of disk. All apps
share it. The Windows of each app takes another 300 MB.

**Settings** of an app has:

| Setting | What it does |
|---------|--------------|
| Show among my apps | Whether Spotlight and the start menu have it |
| This is a game | Starts it with [GameMode](https://github.com/FeralInteractive/gamemode), and [the AI gives it the graphics card](../strata/index.md#while-a-game-runs). On by itself for what looks like a game |
| Show frames per second | Draws [MangoHud](https://github.com/flightlessmango/MangoHud) over it |
| Program | Which program the app starts |

## If something doesn't work

The page of an app has what helps most often, in this order:

1. **Proton version**: another one, or the newest GE-Proton or UMU-Proton, which it downloads.
2. **Parts of Windows**, such as Visual C++ or .NET, which some programs expect to be there.
3. **Show log**, for the end of what the last run printed.

Some programs can't work. Several online games refuse Linux with their anti-cheat; [Are We
Anti-Cheat Yet](https://areweanticheatyet.com) lists them. Microsoft Office and Adobe's programs
rarely install. Office and other programs that need no graphics card run in a
[virtual machine](../vm/index.md).

Proton is no sandbox. A Windows program can read and change the owner's files like any other
program, so only open what you trust.

## How it works

[`umu-launcher`](https://github.com/Open-Wine-Components/umu-launcher) runs Proton outside of Steam,
in the container Steam uses, and downloads both. It is in Arch's repositories.

- **Every app has a Windows of its own**, what Wine calls a prefix, in
  `~/.local/share/tessos/windows/ID/windows`. One app can't break another, and removing an app
  removes everything it installed. Beside it are `app.conf` with the settings, `icon.png` and `log`.
- **An app keeps its Proton.** It gets the newest [GE-Proton](https://github.com/GloriousEggroll/proton-ge-custom)
  when it is installed and stays on that version until the owner picks another, so that no update
  breaks a working app. When its version is gone, it takes the newest there is.
- **The program is found** by the shortcuts the installer leaves in the Start menu, or else among
  the programs it installed.
- **The launcher** is `~/.local/share/applications/tessos-windows-ID.desktop`, which runs
  `tess-proton --launch ID`. A program that fails within 15 seconds opens the app's page.
- **Apps have the size of the desktop.** Each start writes the [scale](../desktop/x11.md) into
  `pfx/user.reg` of the prefix as `LogPixels`, and into `dpi` beside `app.conf`. Games stay at 96,
  since Windows shows a game that knows no scales in a lower resolution. A value the owner chose in
  `winecfg` stays.
- **The 32-bit graphics drivers** that games need come with the plugin, for the cards in the
  computer.

`tess-proton --simulate` shows sample apps and changes nothing.

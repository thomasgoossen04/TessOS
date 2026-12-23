# AppImages

`tess-appimage` opens `.AppImage` files: programs that come as one file, with everything they need
inside. This page covers what it offers and how it works.

## Opening one

Open the file in [Files](../files/index.md) or on the desktop. A window shows the program's name,
version and icon, and asks what to do:

| Choice | What it does |
|--------|--------------|
| **Add to my apps** | Moves the file to `~/Applications` and shows the program in the start menu, Spotlight and the dock with its own name and icon |
| **Run once** | Starts it, and asks again next time |
| **Always run** | Starts it, and opening this file starts it right away from then on. The file stays where it is |

A download doesn't have to be made executable first. If the program is among your apps already, the
first choice is **Update**, which puts this file in the place of the one you have.

A program that ends with an error within three seconds brings the window back with what it printed.

**AppImages** in the start menu lists the added apps, to start or remove them, and the files that
start without asking, which can ask again. Removing an app deletes its file. What the program saved
elsewhere stays.

## How it works

An AppImage is a small program followed by a squashfs file system. `tess-appimage` finds the file
system from the header of the program and takes only the `.desktop` file and the icons out of it with
`unsquashfs`, so **nothing of the file runs before you choose**. A file for another processor and an
incomplete download are told apart from a working one the same way. An older AppImage, or one with
another file system, can be run and added too, under the name of its file and without an icon.

| Path | What it is |
|------|------------|
| `~/Applications/NAME.AppImage` | An added app |
| `~/.local/share/applications/tessos-appimage-ID.desktop` | Its launcher, which also holds its version and the path of its file |
| `~/.local/share/tessos/appimages/ID.png` | Its icon |
| `~/.local/state/tessos/appimages` | The files that start without asking |
| `~/.cache/tessos/appimage.log` | What the last program started from the window or a file printed |

- `ID` comes from the name of the `.desktop` file inside, which stays the same between versions.
- The name of an added file has no version in it. Programs that update themselves then replace the
  file, and the launcher keeps working.
- A file that starts without asking is known by its place, size and date. A different file downloaded
  to the same place asks again.
- The launcher keeps what the program's own one says about names, categories, file types and
  arguments, so the program can also open its files and links.

An added app isn't confined: it can do what you can, like any other program.

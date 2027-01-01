# File browser (`tess-files`)

`tess-files` manages the owner's files and is the file picker other programs open. `Super+F` opens
it. It works without any AI; [search by meaning](#search-by-meaning) is a setting the owner turns on.

## Browsing

Folders show as a list with columns or as a grid with previews (`Ctrl+1`, `Ctrl+2`), in tabs
(`Ctrl+T`, `Ctrl+W`, `Ctrl+Tab`). The sidebar holds the owner's folders, the trash, bookmarks, drives
and network shares. The path can be clicked, or typed after `Ctrl+L`. `Space` shows a preview of the
selected file and `Ctrl+H` the hidden files. Typing a name selects the first file that starts
with it.

The previews are drawn from what is in a file: pictures and videos, but also documents, code, tables, fonts and
3D models. [`tess-preview`](../preview/index.md) makes them, and *Open in Preview* in a file's menu shows the
file in a window. They are kept in `~/.cache/tessos/thumbnails`, so files whose names suggest keys or
passwords have none.

Files are selected with clicks, `Ctrl`, `Shift`, the arrows or a rectangle drawn beside them.

Dragged files follow the mouse as a picture, over every window. They can be let go of on a folder, a
tab's path, the sidebar, the trash, the list of another window, the desktop and any program that takes
files; files from other programs can be dropped in the same places. Dragging moves them, and copies
them with `Ctrl` held or where the program they come from doesn't let them go. A label says which,
and where to. Held over a tab, files open it, and at the edge of the list they scroll it. On
compositors without drag and drop files can only be dragged inside the window.

Files can be cut, copied and pasted between `tess-files` and other programs; pasting a picture
makes a file of it.

The window has the theme's background color without its decorative backdrop, and is frosted glass in
Glass, [like Settings](../settings/index.md).

A window that is closed while it copies, moves or extracts asks first: it can close once that is done,
or stop it and close.

View, order, hidden files, preview and sidebar are kept in `~/.config/tessos/files.conf`.

## The desktop

The files of `~/Desktop` are icons over the wallpaper and under the windows. A new system shows them;
*Show icons on the desktop* on the Wallpaper page of [Settings](../settings/index.md#wallpaper) turns
them off. It is `tess-files` under the name `tess-desktop`, a [widget](../shell/index.md) in
`shell.conf`:

```ini
[desktop]
monitor = all
```

Every connected monitor gets its own desktop surface, so drag-selection, menus and icons work on
every screen. `monitor` can also name a single monitor to use, such as `DP-1`; `hidden = true`
turns the icons off, and `extensions = true` shows file names with their extensions.

Names leave out the extension, except where that would make a file pass for another kind, such as
`photo.jpg.exe`. A shortcut to a program (a `.desktop` file, such as the one Steam puts there) has
the program's icon, and the name of the installed program it is a copy of.

Icons are opened, selected, renamed, copied, pasted and thrown away as in the window, with the same
keys and menus. A folder opens in a window. Dragging an icon puts it in another place on its
monitor, or into the folder it is dropped on. Each file appears on one monitor: files added to
`~/Desktop` from elsewhere land on the primary monitor (the one closest to `0, 0`), while folders,
files and pasted items created on a monitor land on that monitor.

There is one selection over all monitors. A rectangle can be started on any of them and drawn on over
an edge onto the next, and opening, copying, dragging, deleting and the menu act on all that is
selected, whichever monitor the key or click is on. A click beside the icons of one monitor clears the
selection on all. The monitors' processes tell each other what is selected over sockets in
`$XDG_RUNTIME_DIR/tess-desktop-<display>/`, and Hyprland says where each monitor's icons start, beside
its bars. Dragging icons within a monitor moves only that monitor's icons; on another monitor or in a
folder, all selected ones go.

Icons move between monitors by dragging them there, with *Move to `<monitor>`* in the file menu or by
cutting and pasting (`Ctrl+X`, `Ctrl+V`). Places and monitors are kept by name in `~/.local/state/tessos/desktop-icons`; when a monitor is unplugged its
icons appear on the primary monitor and return when it comes back, and places off a smaller monitor
return when a larger one comes back. New files take the first free place, down and then to the
right, and *Arrange by name* puts the icons on that monitor in order. Files move between the
desktop and a window with copy and paste.

The icons need Vulkan. Without it, as in a VM without a graphics card, a transparent surface is black
and would hide the wallpaper, so they stay off.

## Shortcuts to programs

Opening a `.desktop` file starts its program, on the desktop and in windows; *Open with* opens the
file itself. One that isn't executable, as after a download, first shows the command it runs, since
its name and icon can claim to be anything. **Trust and start** makes it executable, so it starts
without a question from then on. Shortcuts that belong to the system never ask.

## Changing files

Copying, moving, compressing and the like run in the background, with their progress and a button to
stop them in the sidebar. `Ctrl+Z` undoes them, except for what was deleted or replaced. When names are
taken the window asks whether to keep both, replace or skip.

`Delete` moves files to the trash that other Linux programs share, on the drive the files are on. A
drive that can't have a trash is asked about before anything is deleted there.

*Open with* lists the programs made for a file first, and can make one of them the default. Defaults
are the ones `xdg-mime` keeps.

## Archives

Zip, 7z, rar and tar archives, compressed or not, open like folders: double-click or `Enter` shows
what is inside, with the archive in the path. Files in it open in their programs, from a private copy
that is read-only, and `Ctrl+C` there and `Ctrl+V` in a folder takes out just the chosen files and
folders. Nothing inside can be changed.

- **Dragging** takes files out to a folder, another window, the desktop or another program. They are
  unpacked as the drag starts, and a large one is carried over once it is ready.
- **Extract all**, in the toolbar and the menu, asks for the folder, which starts as one named after
  the archive beside it, and whether to show the files when done. Names that are taken there are
  asked about like those of a copy. Several archives each get a folder of their own in the one chosen.
- **Extract here** unpacks beside the archive without asking, never over what is there.

A `.tar.gz` and its like come out in one step, and a single compressed file (`.gz`, `.xz`, `.zst`,
`.bz2`) as the file it holds.

A locked zip, 7z or rar asks for its password, and asks again when it is wrong. The password is kept
only while the window is open, and is piped to [7-Zip](https://www.7-zip.org), never put on a command
line that other users can read. *Compress* takes an optional password for zip (AES-256) and 7z, which
also hides the names.

An archive never writes outside the folder it is extracted into: one with entries that would is
refused, and links that lead out are left out.

## Drives and servers

Drives come from udisks. Clicking one mounts it, after asking for the passphrase of an encrypted one,
and ejecting writes everything out and turns the drive's power off. The drives of the system itself
are left out.

*Connect to a server* takes Windows shares, SFTP, FTP, WebDAV and NFS addresses, such as
`smb://nas/photos`. gvfs connects them and shows them as folders, so every program can open their
files. NFS needs the `gvfs-nfs` package. Passwords are not kept.

## Search

`Ctrl+F` finds files by name in the open folder and those below it, or in the whole home folder with
*Everywhere*. `*.pdf` matches a pattern and `type:image` a kind of file. Folders that programs
make, such as `node_modules`, are passed over.

### Search by meaning

A small AI model finds files by what they are about: *holiday plans* also finds a list of hotels.
What it finds comes under the files found by name. The owner turns it on from the search bar or the
menu at the right of the toolbar, which installs `llama-cpp` and downloads the model.

| | |
|-|-|
| Model | IBM Granite Embedding 107M multilingual, 8 bits, 121 MB, Apache 2.0 |
| Runs on | The processor, with about 0.5 GB in memory while it is on |
| Reads | Names, places and the start of the text of files in the home folder |
| Keeps | `~/.local/share/tessos/files-index.g1s`, readable by the owner only |

Granite was chosen over larger models because it finds the right file in several languages, is quick
enough without a graphics card, and leaves that card to games and to
[the model of the computer](../strata/index.md).

Nothing leaves the computer. Files whose names suggest keys or passwords are known by name only.
Turning it off stops the model, and *Turn off and delete* also removes the model and everything
it learned.

## The file picker

Programs that use the desktop portal get `tess-files` to open, save and choose folders, with the
kinds of files and choices the program offers. "Show in folder" in other programs opens a window with
the file selected.

## Command line

| Command | What it does |
|---------|--------------|
| `tess-files [folder]` | Opens a window |
| `tess-files --select <files>` | Opens their folder with them selected |

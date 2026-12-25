# Wallpaper Engine

`tess-wallpaper-engine` is a [plugin](../plugins/index.md) that shows the wallpapers of
[Wallpaper Engine](https://www.wallpaperengine.io) on the desktop, for owners who have it on Steam.
This page covers how it is used, what can be shown and how it works.

## Using it

1. Install Wallpaper Engine in Steam. It never has to run: only its files are used.
2. Subscribe to wallpapers in the Steam Workshop. Steam downloads them.
3. Choose one in *Settings → Wallpaper → Wallpaper Engine*, for every monitor or one. **Refresh** looks
   again for what Steam has downloaded since.

The wallpapers that come with Wallpaper Engine and those of the owner's own in `projects/myprojects`
are in the list too, those that come with it at the end. They [pause](index.md#pausing) like every
wallpaper that moves.

## Changing a scene

Settings has the [frame rate, speed, size, sound, resolution](index.md#settings), particles and mouse for all
scenes. *This wallpaper* has what the author of the shown one made changeable, its properties: colors,
switches, sliders and lists. They are kept for each wallpaper, by the names its `project.json` gives them:

```ini
[engine:1155502386]
schemecolor = 1.0000 0.5000 0.0000
```

A value the property can't have is left out. Properties that are texts or files of the owner's aren't
offered. The renderer starts a scene anew for every change, so Settings waits until one is settled.

The resolution is that of the picture the scene is put together in. Effects on a single layer keep the
size of that layer. Videos are always played at their own.

## What can be shown

| Kind | Shown |
|------|-------|
| Scenes | Yes, in 2D. The renderer can't read those in 3D, among them *Neon Sunset* and *Ricepod*, which come with Wallpaper Engine |
| Videos | Yes, by the player of all other videos |
| Web pages | No |
| Programs | No |

Settings has the renderer read a scene before it puts it on the desktop, and says so when that fails.
Some scenes look different from how they do on Windows, since the renderer is a rewrite by others.

Web pages are left out because the renderer draws them with a Chromium that stays at an old version and
runs without its sandbox, while anyone can put a page in the Workshop. Without Chromium the renderer is
also a small part of its size.

## How it works

`tess_wallpaper::engine` reads Steam's `libraryfolders.vdf` for the drives Steam installs to, and finds
Wallpaper Engine and the downloads of its Workshop (`steamapps/workshop/content/431960`) on them. Each
folder with a `project.json` is a wallpaper, and its name is the id in `wallpaper.conf`:

```ini
wallpaper = engine:1155502386
```

An id instead of a path keeps working when the owner moves Wallpaper Engine to another drive.
What a `project.json` names is only used when it is inside its folder.

Scenes are drawn by [linux-wallpaperengine](https://github.com/Almamu/linux-wallpaperengine), one process
for each monitor, on the background layer. `pkg/linux-wallpaperengine` builds it from a pinned commit
with three patches:

- `no-browser.patch` takes out Chromium.
- `control.patch` adds `--control`: the lines `pause` and `play` on the standard input stop and start the
  drawing, and its end ends the program. While paused it still answers the compositor, which would
  close the connection of a program that was merely frozen.
- `playback.patch` adds `--speed` and `--resolution`, and makes a paused scene silent.

The renderer takes a color in whole numbers for one from 0 to 255, while authors write `1 0 0` for red. The
service therefore gives it every color with decimals.

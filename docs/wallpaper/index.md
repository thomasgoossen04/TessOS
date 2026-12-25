# Wallpaper

`tess-wallpaper` shows the wallpaper of every monitor: a picture, a video or a live scene, one for
all of them or one each. Desktop setup and [Settings](../settings/index.md#wallpaper) write what to
show; `tess-setup --startup` starts it at login. It works without a network; only picking a video of
the catalog downloads something.

## What it can show

- **Pictures**: the [ones that ship with TessOS](../wallpapers.md) and PNG, JPEG and WebP files.
- **Videos**: from the [catalog](#the-catalog) or files of the owner's own (MP4, WebM, MKV, MOV,
  GIF). They fill the monitor and play without sound unless [told otherwise](#settings), and start over at their end with a cut.
- **Wallpaper Engine**: the scenes and videos of [Wallpaper Engine](engine.md) on Steam, with its
  plugin.
- **Live scenes**: Aurora, Waves, Drift, Stars and Rain, drawn by the graphics card in the colors of
  the owner's theme. A change of theme recolors them at once.

`tess-wallpaper --live aurora --window` shows a scene in a window on any Linux desktop. The program
also draws the [screen saver](../oled/index.md#screen-saver) of OLED monitors.

## Settings

`~/.config/tessos/wallpaper.conf` is read again whenever it is saved:

```ini
wallpaper = live:aurora
pause-covered = true
pause-battery = true
pause-games = true
fps = 30
speed = 100
volume = 0
resolution = 100
scaling = fill
particles = true
mouse = true
parallax = true
keep-gb = 5

[DP-2]
wallpaper = /home/me/Videos/sea.webm

[engine:1155502386]
schemecolor = 1.0000 0.5000 0.0000
```

| Key | Values | Default |
|-----|--------|---------|
| `wallpaper` | `preset:<name>`, `live:<scene>`, `engine:<id>` or the path of a picture or video | `preset:glass` |
| `pause-covered` | Pause on a monitor whose wallpaper is behind a window | `true` |
| `pause-battery` | Pause while the computer runs on its battery | `true` |
| `pause-games` | Pause everywhere while a game runs | `true` |
| `fps` | Frames a second of live scenes and those of Wallpaper Engine, 5 to 240 | `30` |
| `speed` | How fast scenes and videos move, 10 to 400 percent | `100` |
| `volume` | The sound of videos and of Wallpaper Engine's scenes, 0 to 100 percent. A wallpaper on several monitors sounds on one | `0` |
| `scaling` | How videos and Wallpaper Engine's scenes fit the monitor: `fill`, `fit` or `stretch` | `fill` |
| `resolution` | The size a scene of Wallpaper Engine is drawn at, 10 to 200 percent of its own | `100` |
| `particles`, `mouse`, `parallax` | Whether scenes of Wallpaper Engine show particles, react to the mouse and move their layers with it | `true` |
| `keep-gb` | The space downloaded videos may take, in gigabytes | `5` |

A section named after a monitor gives it a wallpaper of its own, and one named `engine:<id>` holds the
[changed properties](engine.md#changing-a-scene) of a wallpaper of Wallpaper Engine. [OLED protection](../oled/index.md#wallpaper) can show black or rotating pictures instead. Without the
file, the picture chosen
in desktop setup is shown. When a file is missing, or a scene of
Wallpaper Engine keeps failing, the monitor shows the Glass picture.

An update of the package replaces the program while it runs. The service notices within half a minute and
starts itself again, for which the wallpaper is gone for a moment.

## Pausing

What moves costs power and part of the graphics card, so it stops where nobody can see it: on a
locked session, on a monitor that is off, and behind a full-screen window or one that covers 88% of
the monitor, which a single tiled window does. A game is one the
[local model](../strata/index.md) steps aside for. Paused videos and scenes keep their last frame and
draw nothing.

## The catalog

The package ships a list of videos with a small picture of each in
`/usr/share/tessos/live-wallpapers/`. The videos themselves come from their publishers' own servers
when the owner picks one: ESA/Hubble, ESA/Webb, ESO and Wikimedia Commons. All have a license that
allows it, and Settings shows the credit and the license, with a link to the publisher's page.

A list that ships with releases needs no server or account of TessOS's own and tells nobody what the
owner looks at. Stock video sites such as Pexels and Pixabay don't allow wallpaper apps or need a key
for each user.

Downloads go to `~/.local/share/tessos/wallpapers/`, continue where they stopped and are compared
with the SHA-256 or SHA-1 checksum in the list. Over `keep-gb` the oldest ones are removed, never one
that is on a monitor.

### Adding a video

Add an entry to `assets/live-wallpapers/catalog.json` and a 480 by 270 picture named `<id>.jpg` beside
it:

```json
{"id": "hubble-heic2608a", "title": "Trifid Nebula", "group": "Space", "credit": "NASA, ESA, STScI",
 "license": "CC BY 4.0", "page": "https://…", "url": "https://…/heic2608a.mp4",
 "width": 3840, "height": 2160, "bytes": 124365147, "sum": "sha256:…"}
```

It must be at least 1920 pixels wide, with a license that allows sharing, and free of titles, logos,
captions and credits; look at its first and last seconds. `cargo test -p tess-wallpaper` checks the
list.

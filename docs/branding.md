# Branding

The TessOS logo, its colours and the files that hold it.

## The logo

The mark is an isometric "T" with a thin highlight around its front face. The wordmark reads
"TessOS" in Chakra Petch SemiBold (SIL Open Font License), with "OS" in the brand orange.

| File in `assets/logo/` | Use |
|------|-----|
| `tessos-mark.svg` | The mark alone: icons and small spaces |
| `tessos-logo-dark.svg` | Mark and wordmark on a dark background |
| `tessos-logo-light.svg` | Mark and wordmark on a light background |

The wordmark is stored as paths, so the files render without the font installed.

## Colours

| Part | Colour |
|------|--------|
| Brand orange: front face and "OS" | `#e0862b` |
| Top face | `#e9a866` |
| Edge highlight | `#eebc8a` |
| Side face | `#92571c` |
| Wordmark on dark | `#e8eaf0` |
| Wordmark on light | `#1d2029` |

## App icons

Each app with a window has `crates/<app>/files/tess-<app>.svg`, which its package installs in
`/usr/share/icons/hicolor/scalable/apps` and its `.desktop` file names. Windows carry the same name as
their class, so the window switcher, the dock and Spotlight show that icon.

An icon is a tile of 112 with corners of 26 on a canvas of 128, in a vertical gradient of a colour no
other app has, with one white shape that is still clear at 20 pixels. Plain paths and shapes without
`transform` also draw right in ImageMagick without librsvg.

| App | Tile | Shape |
|-----|------|-------|
| Settings | Grey | Gear |
| Code | Indigo | `</>` |
| Fiction Writer | Plum | Open book and star |
| Files | Blue | Folder |
| App Store | Brand orange | Bag with an arrow |
| Task Manager | Green | Pulse |
| Disk Manager | Teal | Drive |
| Passwords | Red | Padlock |
| Virtual machines | Purple | Cube on a screen |
| Windows apps | Pink | Window with a play sign |
| AppImages | Brown | Box |
| Preview | Gold | Eye |

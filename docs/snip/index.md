# Snipping tool (`tess-snip`)

**Super+S** freezes the screen: every monitor shows a still picture of itself, slightly dark, so a
menu, a tooltip or a moment of a video stays there while you pick what to capture.
[Settings → Keybinds](../settings/index.md) gives it other keys.

## Picking

The bar at the top chooses what a press picks. The size in the monitor's own pixels shows beside it.

| Mode | What to do |
|------|------------|
| Area | Drag over it |
| Window | Click a window; a floating one comes with its title bar |
| Screen | Click a monitor |

A window is cut out of the picture of the screen, so it comes as it is seen, with whatever covers it.
An area lies on one monitor.

What you pick is **copied at once**, ready to paste. The rest of the screen stays dark and a toolbar
appears beside the area. To leave, press Enter or Esc, or click beside the area.

## Drawing on it

The toolbar has a pen, a highlighter, an arrow, a box and a filled box that covers what nobody should
read, in six colors. Drag inside the area to draw.

| Button | Keys | Effect |
|--------|------|--------|
| Undo | `Ctrl+Z` | Takes back the last drawing |
| Pick something else | | Back to picking, without the drawings |
| Save | `Ctrl+S` | Saves a PNG in `Screenshots` in your Pictures folder and closes |
| Copy (Done without drawings) | `Enter`, `Ctrl+C` or a click beside the area | Copies it with the drawings and closes |
| Close | `Esc` | Closes; the clipboard keeps the area without drawings |

The picture has the monitor's full resolution, also on a scaled monitor. A notification says where a
file was saved, or what went wrong.

## Trying it in a window

`tess-snip --picture photo.png` shows a picture in an ordinary window in place of the screen, on any
Linux desktop. Copying and saving work as usual.

## In the VM

Press **Super+S** with a few windows open, drag over an area and paste it into a program that takes
pictures. Pick a window and a screen too, draw on one, and save it.

# Notifications and media keys

Hyprland starts `tess-notifications` at login. It owns `org.freedesktop.Notifications` on
the session bus and shows plain text in the top right without taking keyboard focus.

Press **Super+N** to open or close history. The panel holds up to 50 messages in memory,
newest first. **Clear** empties it. **Do not disturb** sends messages straight to history
while keeping media key feedback visible; [quick settings](../bar/index.md#quick-settings) has the
same switch. Both the history and the switch last for the session.

A popup lasts five seconds unless the sender specifies a timeout. A zero timeout keeps it
open until dismissed. The close button leaves a copy in history. Transient messages and
messages withdrawn by their sender leave no copy.

## Commands

Run `tess-notifications` with one of these arguments.

| Argument | Effect |
|---|---|
| `history`, `dnd`, `clear` | Toggle history, toggle Do not disturb, or empty history |
| `volume-up`, `volume-down`, `mute`, `mic-mute` | Change the default device through `wpctl` |
| `brighter`, `dimmer` | Adjust the backlight through `brightnessctl` |
| `play-pause`, `pause`, `stop`, `previous`, `next` | Control a media player through `playerctl` |

The hardware keys run the corresponding commands. Volume and brightness change in five percent
steps. A short overlay shows the result or reports an unavailable device or player.

## In the VM

Run `notify-send "Download complete" "Open Downloads to view the file"`. Check that it appears
and expires, then find it with **Super+N**. Turn on Do not disturb, close history, send another
message and check that it appears only in history. Try the volume, brightness and playback keys.

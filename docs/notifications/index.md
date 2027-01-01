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

A click on a notification, on the screen or in history, closes it and the history. One that has a
`default` action sends it to the program (`ActionInvoked`), and the program's window comes to the
front: the one of the sending process, or else of the desktop entry or program name it gave. Without
a window to go to, the notification just closes. The service gives no activation token, so it brings
the window forward itself. Other actions have no buttons.

## Battery

On a computer with a battery the service warns while the charger is not connected:

| Left | What happens |
|---|---|
| 20% | A popup for ten seconds |
| 10% | A popup that stays, also with Do not disturb on |
| 5% | The same, and a minute later the computer locks and suspends |

Connecting the charger takes the warning away and calls off the suspend. A computer that is woken
at 5% without a charger is warned again and gets another minute. Suspending keeps the session
in memory, which lasts a while on what is left; TessOS doesn't hibernate, because its
[swap](../desktop/index.md#swap) is in memory.

## Commands

Run `tess-notifications` with one of these arguments.

| Argument | Effect |
|---|---|
| `history`, `dnd`, `clear` | Toggle history, toggle Do not disturb, or empty history |
| `volume-up`, `volume-down`, `mute`, `mic-mute` | Change the default device through `wpctl` |
| `brighter`, `dimmer` | Adjust the backlight through `brightnessctl` |
| `play-pause`, `pause`, `stop`, `previous`, `next` | Control the [current player](../music/index.md#which-player) |

The hardware keys run the corresponding commands. Volume and brightness change in five percent
steps. A short overlay shows the result or reports an unavailable device or player.

## In the VM

Run `notify-send "Download complete" "Open Downloads to view the file"`. Check that it appears
and expires, then find it with **Super+N**. Turn on Do not disturb, close history, send another
message and check that it appears only in history. Try the volume, brightness and playback keys.

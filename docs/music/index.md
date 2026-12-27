# Music

`tess-music` is the [plugin](../plugins/index.md) `music`. It shows what plays, from Spotify and other
music apps to the video in the browser, and controls it.

| Where | What |
|-------|------|
| Bar | The [`media` module](../bar/index.md#built-in-modules): cover, title and artist, with the controls under the mouse |
| Popup of the module | The cover or the picture of the video, the place in it, shuffle and repeat, the volume of that player, and the other players |
| Lock screen | The song and its controls, for anyone at the computer. Its title is shown there too |
| Desktop | A [widget](../shell/index.md) with the cover, the song and its controls. Off until the owner turns it on |
| Notifications | Which song starts. Off until the owner turns it on |

**Settings → Music** turns these on and off, hides players, and sets up Spotify.

## Which player

Players are the programs that speak [MPRIS](https://specifications.freedesktop.org/mpris-spec/latest/)
on the session bus. Browsers do so for the page that plays. One that plays comes before one that is
paused, and then the one used last, which `playerctld` keeps track of. The bar, the lock screen, the
widget, the commands and the media keys all take the first. The popup can control another.

A control that a player doesn't support is left out: a video in Firefox has no shuffle.

The volume is that of the player's own sound in PipeWire. A player that is paused may have none.

## Settings

`~/.config/tessos/music.conf`:

| Key | Value | Default |
|-----|-------|---------|
| `ignore` | Players that never show, separated by commas, such as `firefox` | none |
| `notify` | `true` says which song starts | `false` |
| `lock` | `false` keeps it off the lock screen | `true` |
| `client_id` | The app the owner registered with Spotify | none |

The widget is the section `[music]` of `shell.conf`. `size` is its width and height, `380 132` by default.

## Commands

| Command | What it does |
|---------|--------------|
| `tess-music play-pause`, `play`, `pause`, `stop`, `next`, `previous` | Controls the current player |
| `tess-music status` | Lists the players and what they play |
| `tess-music widget on`, `off` | The widget on the desktop |
| `tess-music lock song`, `previous`, `play`, `next` | Prints a text of the lock screen |
| `tess-music watch` | Sends the notifications. The plugin starts it at login |

## Spotify

The Spotify app needs no account here to show in the bar. Connecting an account adds playlists, liked
songs, search and devices to the popup, and a heart for the song that plays.

Spotify gives that only to registered apps, and an app of one person only to a few people. So each
owner registers their own, which takes Spotify Premium. Settings → Music has the steps:

1. Make an app on [Spotify's dashboard](https://developer.spotify.com/dashboard).
2. Give it the redirect URI `http://127.0.0.1:8898/callback` and choose Web API.
3. Paste its client ID in Settings.
4. Connect, and agree in the browser.

The sign-in is kept in the [keyring](../desktop/index.md#keyring), and **Disconnect** removes it.
Spotify asks to sign in again after six months. Nothing of Spotify's library is written to disk.

[Spotify's terms](https://developer.spotify.com/policy) keep its content away from AI models, so
[Tess](../chat/index.md) has no access to this part, and `tess-music` has no commands for it.

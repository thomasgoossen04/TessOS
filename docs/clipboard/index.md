# Clipboard history (`tess-clipboard`)

**Super+V** shows what you copied, the latest first: text, pictures and files. Type to search it.

| Keys | Effect |
|------|--------|
| `Enter`, or a click | Copies the entry again and pastes it in the window you were in |
| `Shift+Enter` | Only copies it |
| `↑` `↓`, `Page Up` `Page Down` | Move the selection |
| `Del`, or the bin of an entry | Deletes it, while the search field is empty |
| `Esc`, `Super+V`, or a click elsewhere | Closes the history |

**Clear all** and `tess-clipboard clear` empty it. [Settings → Keybinds](../settings/index.md) gives it
other keys.

Pasting presses `Ctrl+V`, or `Ctrl+Shift+V` for text in a terminal. In a program that pastes with other
keys, the entry is on the clipboard.

## What it keeps

The history is only in memory: it is never written to a disk, and logging out ends it. It holds 100
entries and 128 MiB, with at most 32 MiB for one, and drops the oldest first. Something copied again
moves to the top.

Whatever is marked as a password stays out, as [Passwords](../vault/index.md) and other password
managers do. A password copied from a program that doesn't mark it is text like any other: delete it.

## How it works

The session starts `tess-clipboard serve`, which follows the clipboard with `wl-paste --watch`. Of the
types a program offers it keeps one: files, else text, else a picture. Formatting such as HTML is not
kept. The first 32,000 characters of a text are searched.

The panel is a process of its own that gets the list and the small copies of pictures. It ends when it
closes, and with it the memory that the graphics driver takes, so waiting costs about 2 MB besides
what was copied.

`tess-clipboard --simulate` shows sample entries in an ordinary window.

## In the VM

Copy a few texts, a picture and a file, press **Super+V** and paste an older one with Enter, in a
terminal too. Search for a word of one. Run `wl-copy --sensitive secret` and check that it isn't there.

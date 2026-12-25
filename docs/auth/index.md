# Password window (`tess-auth`)

`tess-auth` is the window that asks for a password, in the theme of the desktop. It says which program
asks and why. It lies above every other window and has the keyboard to itself, so nothing you type
ends up elsewhere. `Enter` confirms and `Esc` cancels. In the first moment
`Enter` only clears the field, as it was meant for the window you were typing in.

## Who asks through it

| Program | When |
|---------|------|
| Apps that need an administrator, such as a disk manager, and `pkexec` and `systemctl` | Always. They ask [polkit](https://polkit.pages.freedesktop.org/polkit/), and this is its agent for the desktop |
| `sudo` in a terminal | With **sudo in the terminal** on |
| `ssh`, and `git` for a server that wants a password | With **SSH and Git** on, in programs opened from then on |

The switches are in **Settings → Accounts → Password window** and off at first. They are saved in
`~/.config/tessos/auth.conf`.

`sudo` remembers a password for some minutes as always, and asks for none in that time. Without a
desktop, such as over SSH, it asks in the terminal. `/usr/bin/sudo` always does.

Some windows are not this one: Settings and other TessOS apps ask inside their own window, the
[keyring](../desktop/index.md#keyring) has a window of its own, and so does GnuPG.

## How it works

The session starts `tess-auth serve`, which registers with polkit and waits without a window. If
another agent has the place, it ends `hyprpolkitagent` and takes over. Each request opens the window in a
process of its own, one after the other. The password goes to polkit's own helper, which checks it as
root.

For `sudo`, the desktop's `PATH` starts with `/usr/lib/tessos/auth`. The `sudo` there is a script that
runs the real one with `-A` and `tess-auth` as its askpass program. `ssh` and `git` find the same
program in `SSH_ASKPASS`, unless you have set up another one.

`tess-auth --simulate` shows the window and does nothing with the answer.

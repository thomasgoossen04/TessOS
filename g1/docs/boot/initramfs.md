# What the initramfs needs

For a program built for `x86_64-unknown-linux-gnu` on Arch. `examples/boot/qemu/initramfs.sh` builds
an initramfs from exactly this, and the QEMU tests boot it.

## Libraries

| File | Why |
|---|---|
| `/usr/lib64/ld-linux-x86-64.so.2` | the dynamic loader |
| `/usr/lib/libc.so.6` | |
| `/usr/lib/libm.so.6` | |
| `/usr/lib/libgcc_s.so.1` | unwinding |
| `/usr/lib/libxkbcommon.so.0` | opened at run time: `ldd` and `add_binary` don't see it |

No libdrm, libinput, udev, Mesa or Vulkan.

## Device nodes

`devtmpfs` on `/dev` makes all of them; nothing from `/proc` or `/sys` is needed.

| Node | Used for |
|---|---|
| `/dev/dri/card*` | the display (read and write) |
| `/dev/input/event*` | keyboards (read and write, for the lock lights) |
| `/dev/tty0` | switching the console to graphics mode and back; optional on a kernel without VTs |

The program runs as root.

## Keymap data

libxkbcommon reads `/usr/share/xkeyboard-config-2` (`/usr/share/X11/xkb` is a link to it on Arch).
The whole directory is 4 MB and serves every layout. `XKB_CONFIG_ROOT` names another place.

To ship less, these serve `us`, `de`, `fr` and `us(intl)`, and are what the tests boot
(`examples/boot/qemu/files.list`):

- `rules/evdev`
- `keycodes/evdev`, `keycodes/aliases`
- `types/`: `complete`, `basic`, `pc`, `iso9995`, `extra`, `numpad`, `level5`, `mousekeys`
- `compat/`: `complete`, `basic`, `ledcaps`, `lednum`, `iso9995`, `mousekeys`, `accessx`, `misc`,
  `ledscroll`, `xfree86`, `level5`, `caps`
- `symbols/`: `pc`, `srvr_ctrl`, `keypad`, `inet`, `us`, `de`, `fr`, `latin`, `kpdl`, `level3`

Another layout needs at least its `symbols/` file and the files that one includes; a missing file
makes `run` return `Error::Keymap`. Options such as `ctrl:nocaps` add more `symbols/` files.

Dead keys need `/usr/share/X11/locale/en_US.UTF-8/Compose` (`BootOptions::compose`). Without it they
type nothing, so a passphrase with such a character can't be entered.

## Fonts

None are needed. To give themes their own faces, add the files at these paths, which `g1-ui` looks
up: `/usr/share/fonts/liberation/LiberationMono-Regular.ttf` and
`/usr/share/fonts/liberation/LiberationSans-Regular.ttf` (with their `-Bold` files), or the Noto
files under `/usr/share/fonts/noto/`.

## Kernel

- `CONFIG_DRM` with `CONFIG_DRM_SIMPLEDRM` (built into the Arch kernel) for any machine whose
  firmware gives a framebuffer, or the native driver and its firmware.
- `CONFIG_INPUT_EVDEV`, `CONFIG_DEVTMPFS`, `CONFIG_VT`.
- Keyboard drivers: the modules of mkinitcpio's `keyboard` hook.
- In a virtual machine: `virtio-gpu` and `virtio_input`.

The program waits `display_timeout` for the first screen, so it may start while drivers load.

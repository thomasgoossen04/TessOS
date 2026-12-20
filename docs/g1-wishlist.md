# What TessOS needs from g1

This page lists gaps in g1 that affect TessOS. [The plan](../PLAN.md) tracks the work in TessOS
that depends on them.

## Desktop and boot

### Linux early boot UI

The [disk unlock screen](../PLAN.md#live-g1-uic-disk-unlock) needs `g1-boot` to run a
`g1_ui::View` from the initramfs before the root filesystem mounts. The backend needs to
connect `g1_ui::SoftwareRenderer` to DRM/KMS, including simpledrm and virtio-gpu, without a
desktop session, display server or GPU userspace drivers.

Keyboard input needs evdev with the selected XKB layout and variant, modifiers, editing and
hotplug. On exit or error the backend must release the devices and restore the console so a
text prompt can take over. A masked input example and a list of required initramfs files
would let TessOS test the backend without handling real disk secrets.

### Transparent surfaces

Desktop widgets need a window or layer surface that lets the wallpaper show through around
rounded corners or between controls. The compositor must receive the surface's alpha channel.

## Terminal recovery

### `g1-tui`

`tess fix` needs a chat interface that runs directly on a Linux TTY when the graphical session
is broken. It must work without a window or display server.

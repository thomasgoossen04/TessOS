# What TessOS would like from g1

Building blocks TessOS needs that g1 doesn't have, ordered by when TessOS needs them. None of them is
specific to TessOS. Many overlap with TiaraOS's list (`~/Dev/TiaraOS/docs/g1-wishlist.md`), which has
more detail on them. g1 is developed separately; this list is input for that work, not a spec.

## P1: needed for the desktop

### Linux early boot UI
An opt-in backend to run a `g1_ui::View` from the initramfs without a desktop session, display
server or GPU userspace drivers. TessOS needs a live g1-uic unlock card before mounting root.
Support DRM/KMS including simpledrm and virtio-gpu, CPU rendering of themed cards and text,
and evdev keyboards with XKB layout and variant, modifiers, editing and hotplug. Release devices
and restore the console on exit or error so a text prompt can take over. Provide a masked input
example that never logs the secret and list the files required in the initramfs.

### `g1-dbus`
A minimal D-Bus client and service. Notifications and the tray require TessOS to serve D-Bus names,
which command-line tools can't do. NetworkManager, BlueZ, logind and UPower use it too.

### Waking a `g1-ui` view from another thread
A handle that any thread can use to have `run` draw a frame or deliver an action. Without it a widget
learns of a message only by redrawing on a timer. The Tess widget needs it to be shown and hidden by
a key while keeping its session, and to stream answers.

### Transparent surfaces
A window or layer surface whose background shows what is under it. Desktop widgets need it to sit on
the wallpaper with rounded corners or no card at all.

### An `ImageRenderer` that draws images of different sizes
On the virgl GPU of a virtual machine, a `g1-ui` `ImageRenderer` that has drawn one size draws
nothing, or a clipped image, at another. `tess-ui` makes a new renderer for each image on one device.
Opening a new device for each instead fails there after some dozens.

## P2: useful later

- **`g1-tui`**: a terminal chat view for `tess fix` so the owner can talk to the AI from a TTY
  when the graphical session is broken.

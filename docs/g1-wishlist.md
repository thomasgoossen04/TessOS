# What TessOS would like from g1

Building blocks TessOS needs that g1 doesn't have, ordered by when TessOS needs them. None of them is
specific to TessOS. Many overlap with TiaraOS's list (`~/Dev/TiaraOS/docs/g1-wishlist.md`), which has
more detail on them. g1 is developed separately; this list is input for that work, not a spec.

## P1: needed for the desktop

### `g1-gpu` falling back when Vulkan fails to start
`BackendKind::Auto` tries OpenGL only on `NoBackend`. A loader whose drivers all fail returns
`VK_ERROR_INITIALIZATION_FAILED` from `vkEnumeratePhysicalDevices`, which ends the program, as in a
virtual machine without Venus. The installer covers it by starting itself again with the Vulkan
drivers hidden.

### `g1-ui` drawing on a GPU the compositor accepts
A window's device is opened with the default options, which prefer a dedicated card. Where the
compositor renders on another GPU it may refuse that card's buffers, and the program ends with
`wl_surface.attach: invalid arguments`, as in a virtual machine with a virtio display and a passed
through NVIDIA card. The compositor names its GPU in the `linux-dmabuf` feedback.

### Password input in `g1-ui`
A text input that draws a mark for each character, with copying off. The installer's wizard asks for
the disk passphrase, the user password and Wi-Fi passwords, with its own wrapper that draws
dots over a plain input whose text has no colour.

### Layer surfaces on a chosen monitor
Listing the monitors, opening a layer-shell surface on a given one and hearing when monitors come
and go, so each has its bar and wallpaper widgets.

### Session lock
`ext-session-lock-v1` surfaces for the lock screen. A layer-shell surface leaves the session
unlocked if the program dies.

### `g1-dbus`
A minimal D-Bus client and service. Notifications and the tray require TessOS to serve D-Bus names,
which command-line tools can't do. NetworkManager, BlueZ, logind and UPower use it too.

## P2: useful later

- **`g1-tui`**: a terminal chat view for `tess fix` so the owner can talk to the AI from a TTY
  when the graphical session is broken.

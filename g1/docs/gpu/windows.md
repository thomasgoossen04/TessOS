# Windows

A `Window` opens a native window and reports its events. It exists so a program can draw to the
screen without a windowing dependency; `Device::create_surface` connects it to a device.

```text
let mut window = Window::open(WindowOptions { title: "demo".into(), ..Default::default() })?;
let surface = device.create_surface(&window, SurfaceOptions::default())?;
let mut events = Vec::new();
'frame: loop {
    window.poll_events(&mut events)?;
    for event in events.drain(..) {
        match event {
            Event::CloseRequested => break 'frame,
            Event::Resized { width, height } => surface.resize(width, height)?,
            _ => {}
        }
    }
    let frame = surface.acquire()?;
    // render into frame.texture() ...
    frame.present()?;
}
```

On Linux a window is a Wayland window when a compositor is running and an X11 window otherwise;
`WindowOptions::linux.x11` forces X11 (also under XWayland). Wayland windows ask for server-side
decorations, so compositors that offer them draw the title bar; others show a bare window. Windows
and macOS windows return `Error::Window`. In a web page the window is
[the page's canvas](opengl.md#in-a-web-page).

`poll_events` collects the events that arrived without waiting, and `wait_events` sleeps until one
arrives or a timeout passes. Event and surface sizes are in pixels. Keys are physical keys named by their position on
a US keyboard, with the platform's scancode alongside. A held key repeats as `KeyDown` events with
`repeat: true`. What a key types goes in a separate `Event::Text` after its `KeyDown`, with the
keyboard layout and modifiers applied (on Wayland through `libxkbcommon`, loaded at runtime; without
it there are no `Text` events).

A dead key, such as `~` on the US international layout, types nothing by itself: the key after it
types the composed text, so `~` `a` gives `ã` and `~` `Space` gives `~`. On Linux the sequences come
from the compose table of the user's locale, `~/.XCompose` included, and the Compose key works too.
A key that has no sequence with the dead key before it types after that key's own character, so `~`
`/` gives `~/`.

## The app's name and icon

A Linux desktop finds a window's icon and name in the `.desktop` file that `LinuxOptions::app_id`
names, without its ending: `app_id: "notes".into()` for `notes.desktop`. It also groups windows and
matches compositor rules by it. It is the Wayland app id and the X11 class. Windows without one are
all `"g1"`, so desktops can't tell them from other programs that use g1.

## Frames of a hidden window

A vsynced `present` waits for the display, and on Wayland a window that can't be seen has none: the
call may block until the window shows again. A program that has other things to do meanwhile asks the
window when to draw. `request_frame`, called right before `present`, has the compositor tell when
that frame was shown, and until then `frame_ready` is false:

```text
if window.frame_ready() {
    let frame = surface.acquire()?;
    // render ...
    window.request_frame();
    frame.present()?;
} else {
    window.wait_events(&mut events, timeout)?; // returns early when the answer comes
}
```

Where the window system doesn't say, as on X11, `frame_ready` is always true.

## Clipboard and waking

`set_clipboard` and `clipboard` write and read the text of the system clipboard. Wayland takes it
only from the window with the keyboard, in response to a key or button press. `waker` returns a
`Waker` that any thread can use to end a `wait_events` early, so a program that sleeps until input
also wakes when work in the background has something to show.

## Dragging files in and out

Files held over the window, from this or another program, are `Event::FilesOver` at each move, and
`Event::FilesLeft` once they go. `accept_files` says what letting go of them there would do, which the
program they come from and the pointer are told; a window that never calls it refuses them. Dropped
files come as `Event::FilesDropped` with a `text/uri-list` and the action both sides agreed on. The
list is read on a thread of its own, so a slow program holds up nothing.

`start_drag` hands files of this window to the compositor while the button that began the drag is
held. The picture in `FileDrag::icon` then follows the pointer over every window, and the window hears
of its own files like of any others. `Event::DragEnded` comes when the button is up, since the
compositor keeps that release for itself. With `DropAction::Move`, whoever gets the files moves them.

Only Wayland has this. Elsewhere `start_drag` returns false and no such event comes.

## The mouse pointer

`set_cursor` picks what the pointer looks like over the window, by meaning (`Cursor::Text`,
`Cursor::ResizeColumn`, ...): the system draws it from the user's cursor theme. On Wayland this goes
through `wp_cursor_shape_manager_v1`; a compositor without it keeps the pointer it shows. On X11 the
shapes are those of the X cursor font. `Cursor::Hidden` shows no pointer, on any compositor.

## Blur behind the window

`WindowOptions::blur_behind` has the compositor blur what shows through a window opened with
`transparent: true`, and `set_blur_behind` switches it while the window is open, for a theme that
wants it and one that doesn't. A switch shows with the next frame presented, so it changes together
with the colors drawn for it.

The compositor does the blurring because it alone knows what is behind the window. On Wayland this
goes through `org_kde_kwin_blur_manager`, which KDE Plasma offers while its blur effect is on. The
blur covers the window's whole rectangle, clear parts and the outside of rounded corners included.
Without the protocol, on X11 and on other systems, the setting does nothing.

## Dialogs of other programs

A file dialog of the desktop belongs to another program, which needs a name for the window to put
the dialog over it. `portal_handle` gives that name in the form desktop portals take as
`parent_window`: `wayland:` and a handle from `zxdg_exporter_v2`, or `x11:` and the window's id in
hexadecimal. The window is exported at the first call, and the handle holds until the window closes.
Without the protocol, for layer-shell and lock surfaces and on other systems there is none, and a
portal takes an empty string instead. The [file dialogs of `g1-ui`](../ui/dialogs.md) use it.

## Layer-shell surfaces

Desktop pieces such as bars, launchers and notifications are not windows: they sit at a screen edge,
above or below the windows. Setting `WindowOptions::linux.layer` opens one through the
`zwlr_layer_shell_v1` protocol, which wlroots compositors, Hyprland and KDE Plasma have and GNOME
does not. A bar across the top of the screen that windows stay below:

```text
let window = Window::open(WindowOptions {
    size: (0, 32),
    linux: LinuxOptions {
        layer: Some(LayerOptions {
            anchor: Anchor { top: true, left: true, right: true, ..Default::default() },
            exclusive_zone: 32,
            namespace: "bar".into(),
            ..Default::default()
        }),
        ..Default::default()
    },
    ..Default::default()
})?;
```

`size` is the surface's size in logical pixels. A width or height of `0` stretches it between the two
opposite edges, which both have to be anchored. `monitor` takes a [monitor](#monitors)'s name;
without one the compositor picks. Opening on a name no monitor has fails with `Error::Window`.
`title` and `resizable` don't apply.

| Field | Meaning |
|---|---|
| `layer` | `Background`, `Bottom`, `Top` (the default) or `Overlay`; windows are between `Bottom` and `Top` |
| `anchor` | the edges the surface sticks to; with none it is centered |
| `exclusive_zone` | how far from its edge windows stay out: `0` reserves nothing, `-1` also covers what others reserve |
| `margin` | distance from the anchored edges |
| `keyboard` | `None` (the default), `Exclusive` (takes the keyboard, for a launcher) or `OnDemand` (focused like a window; `None` below layer-shell version 4) |
| `grab` | what happens to the focus until the user presses the mouse elsewhere, see below; `None` by default |
| `namespace` | the name compositor rules match, such as Hyprland's `layerrule`; `"g1"` when empty |
| `monitor` | the `Monitor::name` to show the surface on; `None` leaves it to the compositor |

An `OnDemand` surface loses the keyboard as soon as the mouse is over a window, where the focus follows
the mouse, and `Exclusive` keeps it from every window for as long as the surface is open. `grab` is what
lies between: the surface has the keyboard until the user presses a mouse button outside it. With
`FocusGrab::UntilClick`, for a panel, it then stays open and is focused like a window; with
`FocusGrab::CloseOnClick`, for a menu, it reports `CloseRequested`. The focus goes to what was pressed.
This takes `hyprland_focus_grab_v1`, which Hyprland has.

`Window::set_input_region` lets the mouse through a transparent surface everywhere but in one
rectangle, so that a menu can cover the whole monitor and still leave presses beside it to the windows
there. Without the focus grab protocol a `CloseOnClick` surface keeps all of itself, so it can close itself
for a press outside its menu.

When the compositor closes the surface, as when its monitor goes away, the window reports
`CloseRequested`. Opening fails with `Error::Window` when there is no layer-shell (another
compositor, X11, or `linux.x11`) instead of showing an ordinary window. Like the rest of
`LinuxOptions`, `layer` is ignored on other systems.

## Monitors

`Monitors` lists the monitors and reports when they are plugged in, unplugged or rearranged:

```text
let mut monitors = Monitors::open()?;
for monitor in monitors.list() {
    // monitor.name, description, position, size, pixel_size, scale
}
let mut events = Vec::new();
loop {
    monitors.wait_events(&mut events, Duration::from_secs(60))?;
    for event in events.drain(..) {
        match event {
            MonitorEvent::Added(monitor) => { /* open its surface */ }
            MonitorEvent::Changed(monitor) => {}
            MonitorEvent::Removed(monitor) => {}
        }
    }
}
```

`name` is the connector (`DP-1`) and identifies a monitor, also across replugging into the same
connector. `position` and `size` are in logical pixels of the desktop, `pixel_size` in the monitor's
own, both after rotation, and `scale` is their ratio. A surface on a removed monitor reports
`CloseRequested`; a program with one surface per monitor opens another on `Added`. Each `Window` has
its own connection, so each can run on its own thread.

Monitors are listed on Wayland (`wl_output` and `xdg_output`). Elsewhere, X11 included, `open`
returns `Error::Window`.

## Session lock

`SessionLock` locks the desktop session for a lock screen (`ext-session-lock-v1`). The compositor
then shows and gives input to nothing but the lock surfaces, and keeps it that way if the program
dies. A layer-shell surface gives no such guarantee.

```text
let mut lock = SessionLock::lock()?;
let mut events = Vec::new();
loop {
    lock.wait_events(&mut events, Duration::from_secs(60))?;
    for event in events.drain(..) {
        match event {
            LockEvent::Locked => { /* safe to suspend */ }
            LockEvent::Opened(id) => {
                let surface = device.create_surface(lock.window(id).unwrap(), options)?;
                // draw to it
            }
            LockEvent::Closed(id) => { /* drop its surface */ }
            LockEvent::Surface(id, event) => { /* resize and input, as a window's */ }
            LockEvent::Finished => return Ok(lock.unlock()?),
        }
    }
}
lock.unlock()?;
```

There is one surface per monitor, made by the `SessionLock` itself, also for monitors plugged in
while locked. `window` lends it as a `Window`, which gives its size and scale and takes a
`Surface`; its events come from the lock, and `monitor` says which monitor it covers. All share one
connection, so they belong to the thread that has the lock.

- **Only `unlock` unlocks.** Dropping the `SessionLock`, a panic or a killed process leaves the
  session locked. How to recover such a session is the compositor's business; many let a new lock
  client take over.
- **Draw every surface as it opens.** The compositor may hold `Locked` back until they have content.
- **Don't wait for vsync** (`SurfaceOptions { vsync: false }`) when one thread draws all surfaces: a
  switched-off monitor never asks for another frame and would stall the rest.
- **Resize before drawing.** A lock surface must have exactly the size the compositor gave; drawing
  an old size after a `Resized` event is a protocol error.

`lock` fails with `Error::Window` without a Wayland compositor that has the protocol (GNOME and KDE
Plasma don't) and while another client holds the lock.

## Scale

`WindowOptions::size` and `WindowOptions::min_size` are in logical pixels, and `Window::scale` says
how many pixels each one gets on the window's monitor, so a window is as large on a HiDPI screen as
on any other. On Wayland the scale comes from the fractional scale protocol (`wp_fractional_scale_v1`
with `wp_viewporter`), and on X11 from the `Xft.dpi` resource; it is `1.0` where neither says. A
change that alters the pixel size reports `Event::Resized`.

`WindowOptions::min_size` is sent as `xdg_toplevel.set_min_size` on Wayland and as `WM_NORMAL_HINTS`
(`PMinSize`, scaled by `Window::scale`) on X11. Tiling compositors may still give the window less.
When `WindowOptions::resizable` is `false`, both minimum and maximum size are set to
`WindowOptions::size`.

A `Surface` keeps the window's native handles alive, so dropping the `Window` first is safe.

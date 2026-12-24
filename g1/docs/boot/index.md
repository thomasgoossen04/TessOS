# Early boot

`g1-boot` runs an ordinary `g1_ui::View`, with `g1-uic` themes if you like, in an initramfs before
the root filesystem is mounted: a passphrase greeter, a recovery screen. It needs no Wayland, X11,
desktop session, systemd, GPU userspace driver or network. It is Linux only; elsewhere `run` returns
`Error::Unsupported`.

- [initramfs.md](initramfs.md): the exact libraries, device nodes, data files and modules to ship.
- `examples/boot/`: a masked-input greeter and the QEMU tests.

## Turning it on

```toml
[dependencies]
g1 = { git = "...", features = ["boot", "uic"] }
```

`boot` adds `g1::boot` and turns on `ui`; `uic` adds the themes. No external crates are pulled in.

## Using it

```rust,no_run
use g1_boot::{BootOptions, Keymap, Outcome, run};
use g1_ui::{Cx, Element, TextField, View, column, label, text_input};

struct Greeter {
    secret: TextField,
    focused: bool,
}

impl View for Greeter {
    fn render(&mut self, cx: &mut Cx) -> Element {
        // There may be no mouse: focus the field so typing goes into it.
        if !self.focused {
            self.focused = true;
            cx.focus(self.secret.id());
        }
        let input = text_input(&mut self.secret);
        if input.submitted() {
            cx.close();
        }
        column().padding(24.0).gap(8.0).child(label("Passphrase")).child(input)
    }
}

let mut greeter = Greeter {
    secret: TextField::new("").with_secret(),
    focused: false,
};
let options = BootOptions {
    keymap: Keymap::new("de", "nodeadkeys"),
    ..BootOptions::default()
};
match run(&mut greeter, options) {
    Ok(Outcome::Closed) => { /* use greeter.secret.text */ }
    Ok(Outcome::Cancelled) => { /* offer the text prompt */ }
    Err(error) => eprintln!("{error}"), // the console is usable again
}
```

## How a run ends

| Result | When |
|---|---|
| `Ok(Outcome::Closed)` | the view called `Cx::close` |
| `Ok(Outcome::Cancelled)` | the `cancel` press (Escape by default), `SIGINT`, `SIGTERM`, `SIGHUP` or `SIGQUIT` |
| `Err(Error::Library)`, `Err(Error::Keymap)` | libxkbcommon or the layout's data is missing |
| `Err(Error::NoDisplay)` | no connected screen within `display_timeout` (10 s) |
| `Err(Error::DisplayLost)` | the screen failed later and no other took its place |
| `Err(Error::NoKeyboard)` | no keyboard for `keyboard_timeout` (60 s; `None` waits forever) |
| `Err(Error::Input)` | waiting for input failed |

`Error::is_startup` tells whether the view was never shown. Before `run` returns, and when the view
panics, the screen shows what it showed before, the keyboards are released, the console is back in
text mode and input typed to it is discarded. It waits up to 2 s for held keys to be let go, so that
a held Enter does not reach the text prompt. A process that is killed with `SIGKILL` or built with
`panic = "abort"` can't do this: the kernel releases the display and keyboards, and
`restore_console` puts the console back in text mode.

## The display

`run` takes the first DRM card with a connected screen, at its preferred mode, through dumb buffers:
every mode-setting driver works, `simpledrm` (the firmware's framebuffer) and `virtio-gpu`
included. When a native driver replaces `simpledrm` under a running greeter, it moves to the new
card. Frames are drawn by `g1_ui::SoftwareRenderer`; see [frames](../ui/frames.md) for what it draws.

Limits:

- One screen. Others keep what they showed.
- No mouse, touch or virtual keyboard.
- No rotation. `scale` is 1, or 2 from 1600 rows up, unless set.
- No vsync or page flipping; a frame that changes much may tear once.
- Animated custom shaders stand still, and custom shaders without a CPU form are left out.
- Frames are drawn on the CPU. On a 16-thread desktop a greeter frame after a keystroke took, at
  1080p and 4K: under 1 ms in Dusk; 1 ms and 4 ms in Blueprint and Pixel; 2 ms and 8 ms in Fluent;
  6 ms and 23 ms in Glass. The first frame, which makes the backdrop and the blur, took up to 40 ms
  at 1080p and 125 ms at 4K. A frame in which something behind a frosted panel moves costs as much
  as the first one's blur. Slower machines take proportionally longer: prefer a flat theme there.
- Fonts: Inter is built in. A theme that names a monospace or serif face falls back to Inter unless
  the initramfs holds one (see [initramfs.md](initramfs.md)).

## Keyboards

Every `/dev/input/event*` with letter keys and Enter is held exclusively (`EVIOCGRAB`), including
ones plugged in later: the directory is rescanned four times a second, so no udev is needed. Text
comes from libxkbcommon with `BootOptions::keymap` (layout, variant, model and options), so Shift,
AltGr, Caps Lock, Num Lock and dead keys behave as on the desktop. Held keys repeat after
`repeat_delay` every `repeat_interval`; Enter and Escape never repeat. There is one keymap, with no
switching between layouts.

`Key` names keys by their position on a US keyboard, as on the desktop: on AZERTY, a `Ctrl+A`
shortcut is the key labelled Q.

## Secrets

The backend prints and stores nothing that is typed. The text lives in your `TextField` and,
for one frame, in the event queue of `Ui`; neither is locked in memory or wiped when freed. A
`TextField` with `with_secret` draws marks in place of characters and leaves its text out of
`Debug`. Don't log `InputEvent`s: `Text` holds what was typed.

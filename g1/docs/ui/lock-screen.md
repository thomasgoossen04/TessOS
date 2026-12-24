# Lock screens

`run_lock` locks the session and shows a view on every monitor until the view calls `Cx::close`,
which unlocks.

```rust,no_run
use g1_ui::{
    Cx, Element, LockOptions, TextField, View, column, label, run_lock, text_input,
};

struct LockScreen {
    password: TextField,
}

# fn check(_: &str) -> bool { true }
impl View for LockScreen {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let password = text_input(&mut self.password);
        cx.focus(self.password.id());
        if password.submitted() && check(&self.password.text) {
            cx.close();
        }
        column().full_size().align_center().child(label("Locked")).child(password)
    }
}

run_lock(&mut LockScreen { password: TextField::default().with_secret() }, LockOptions::default())?;
# Ok::<(), g1_ui::Error>(())
```

- **One view, every monitor.** Each monitor has its own layout, focus and hover; the view's state is
  shared, so what is typed on one shows on all. `render` runs once per monitor and tells them apart
  by `cx.viewport()`. Focus the input in `render`, so that typing works without a click on whichever
  monitor has the keyboard.
- **The session stays locked** if the program panics, is killed or `run_lock` returns an error after
  locking. The GPU is opened before locking, and a surface that fails to draw is made again, so a
  passing failure doesn't end the program.
- **`on_locked`** in `LockOptions` is called once the compositor shows only the lock screen: the
  moment from which suspending is safe.
- **It works where `SessionLock` does**: see [session lock](../gpu/windows.md#session-lock).
  Elsewhere it returns the error without showing anything.

Animations run at 60 frames a second without waiting for vsync, so a switched-off monitor doesn't
stall the others.

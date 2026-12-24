# File dialogs

`Cx::open_dialog` shows the desktop's own dialog for choosing files, a folder, or where to save. It
needs the Cargo feature `dialog` of `g1`, which includes `ui`.

```rust,no_run
use g1_ui::{
    Cx, DialogError, Element, FileDialog, FileDialogHandle, FileDialogKind, View, button, column,
    label,
};

#[derive(Default)]
struct App {
    dialog: Option<FileDialogHandle>,
    status: String,
}

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let choose = button("Choose a folder").disabled(self.dialog.is_some());
        if choose.clicked() {
            self.dialog = Some(cx.open_dialog(FileDialog {
                kind: FileDialogKind::OpenFolder,
                title: "Open a project".into(),
                ..Default::default()
            }));
        }
        if let Some(result) = self.dialog.as_mut().and_then(|d| d.poll()) {
            self.dialog = None;
            self.status = match result {
                Ok(Some(paths)) => paths[0].display().to_string(),
                Ok(None) => "Cancelled".into(),
                Err(DialogError::Unsupported | DialogError::Unavailable { .. }) => {
                    "Type a path instead".into()
                }
                Err(error @ DialogError::Failed { .. }) => error.to_string(),
            };
        }
        column().child(choose).child(label(self.status.clone()))
    }
}
```

## The dialog

Every field of `FileDialog` has a default that leaves the choice to the desktop.

| Field | Meaning |
|---|---|
| `kind` | `OpenFile` (the default), `OpenFiles`, `OpenFolder` or `SaveFile` |
| `title` | the title of the dialog |
| `accept_label` | the button that accepts the choice |
| `start_folder` | the folder it opens in |
| `file_name` | the suggested name, for `SaveFile` |
| `filters` | the kinds of file the user can narrow the list to, each a `FileFilter` with a `name` and glob `patterns` (`*.png`) or `mime_types` (`image/*`); not for `OpenFolder` |

Patterns are case-sensitive. Everything here is a suggestion to the user's desktop: a file that
matches no filter can come back, so check what you open. `SaveFile` returns a path and writes nothing.

## The answer

`open_dialog` returns at once with a `FileDialogHandle`. Keep it in the view and call `poll` in
`render`: it gives the answer once, and `None` before and after that. The answer wakes a sleeping app,
so there is no need to ask for frames.

- `Ok(Some(paths))`: what the user chose, never empty, and one path unless the kind is `OpenFiles`.
  Paths keep names that aren't UTF-8.
- `Ok(None)`: the user cancelled.
- `Err(DialogError::Unavailable { .. })`: no dialog could be opened, as there is no service for it.
  `Err(DialogError::Unsupported)` says so for the whole platform. An app can offer a text field.
- `Err(DialogError::Failed { .. })`: the dialog opened and ended without an answer from the user.

Dropping the handle closes the dialog. An app that quits takes its dialogs with it.

## How it works

On Linux the dialog comes from the desktop portal (`org.freedesktop.portal.FileChooser`), called over
[`g1-dbus`](../dbus/index.md). The user gets the file browser of their desktop, a sandboxed app gets
access to what was chosen, and no toolkit is loaded into the app. Each dialog has a thread and a bus
connection of its own, so the UI never waits for it. The portal gets the window's
[`portal_handle`](../gpu/windows.md#dialogs-of-other-programs) and keeps the dialog over the window.
Where the window has no handle, the dialog opens on its own.

macOS, Windows and web pages answer `Unsupported`.

The feature is separate because it adds `g1-dbus`, which most apps don't need. It is a part of
`g1-ui` and not a block of its own because a dialog needs the window and the waker, which only the
driver behind `run` has. A program with its own driver gives a `Ui` both, with `Ui::set_waker` and
`Ui::set_parent_window`.

# File dialog example

The `dialog` feature adds the desktop's file dialogs to `g1-ui`. An app asks for files, a folder or a
place to save, goes on drawing while the user chooses, and needs no GUI toolkit for it.

This example demonstrates:

- a button for each kind of dialog: open a file, open several, open a folder and save;
- a title, the text of the accept button, a suggested file name and filters;
- reading the answer with `FileDialogHandle::poll`, and telling a cancelled dialog from an error;
- closing an open dialog from the app by dropping its handle;
- a text field to type a path into where no dialog is available.

Run it with:

```sh
cargo run -p example-dialog
```

It needs Linux with a desktop portal that has a file chooser, such as `xdg-desktop-portal-gtk`, for the
dialogs themselves. To see the text field instead, run it without a bus:

```sh
DBUS_SESSION_BUS_ADDRESS=none cargo run -p example-dialog
```

See [the documentation](../../docs/ui/dialogs.md).

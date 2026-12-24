//! Buttons that open the desktop's file dialogs, and what the user chose.

use g1::ui::{
    AppOptions, Cx, DialogError, Element, Error, FileDialog, FileDialogHandle, FileDialogKind,
    FileFilter, TextField, View, WindowOptions, button, column, label, row, run, text_input,
};

struct App {
    dialog: Option<FileDialogHandle>,
    status: String,
    /// Shown once a dialog turned out not to be available.
    path: Option<TextField>,
}

fn image_filters() -> Vec<FileFilter> {
    vec![
        FileFilter {
            name: "Images".into(),
            mime_types: vec!["image/*".into()],
            ..Default::default()
        },
        FileFilter {
            name: "All files".into(),
            patterns: vec!["*".into()],
            ..Default::default()
        },
    ]
}

fn dialogs() -> [(&'static str, FileDialog); 4] {
    let open_file = FileDialog {
        title: "Open an image".into(),
        filters: image_filters(),
        ..Default::default()
    };
    let open_files = FileDialog {
        kind: FileDialogKind::OpenFiles,
        title: "Open some files".into(),
        ..Default::default()
    };
    let open_folder = FileDialog {
        kind: FileDialogKind::OpenFolder,
        title: "Open a project".into(),
        accept_label: "Use this folder".into(),
        start_folder: std::env::current_dir().ok(),
        ..Default::default()
    };
    let save = FileDialog {
        kind: FileDialogKind::SaveFile,
        title: "Save the notes".into(),
        file_name: "notes.txt".into(),
        ..Default::default()
    };
    [
        ("Open file", open_file),
        ("Open files", open_files),
        ("Open folder", open_folder),
        ("Save as", save),
    ]
}

impl App {
    fn take_answer(&mut self) {
        let Some(result) = self.dialog.as_mut().and_then(|d| d.poll()) else {
            return;
        };
        self.dialog = None;
        self.status = match result {
            Ok(Some(paths)) => {
                let paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                format!("Chosen:\n{}", paths.join("\n"))
            }
            Ok(None) => "Cancelled".into(),
            Err(error) => {
                if !matches!(error, DialogError::Failed { .. }) && self.path.is_none() {
                    self.path = Some(TextField::new("").with_placeholder("Type a path"));
                }
                error.to_string()
            }
        };
    }
}

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let mut buttons = row().gap(8.0);
        for (name, dialog) in dialogs() {
            let choose = button(name).disabled(self.dialog.is_some());
            if choose.clicked() {
                self.status = "The dialog is open".into();
                self.dialog = Some(cx.open_dialog(dialog));
            }
            buttons = buttons.child(choose);
        }
        self.take_answer();
        let close = button("Close the dialog").disabled(self.dialog.is_none());
        if close.clicked() {
            self.dialog = None;
            self.status = "Closed by the app".into();
        }
        let mut page = column()
            .padding(24.0)
            .gap(16.0)
            .child(buttons)
            .child(close)
            .child(label(self.status.clone()));
        if let Some(path) = &mut self.path {
            let input = text_input(path);
            if input.submitted() {
                self.status = format!("Typed:\n{}", path.text);
                cx.request_redraw();
            }
            page = page.child(input);
        }
        page
    }
}

fn main() -> Result<(), Error> {
    let mut app = App {
        dialog: None,
        status: "Nothing chosen".into(),
        path: None,
    };
    let options = AppOptions {
        window: WindowOptions {
            title: "g1 file dialogs".into(),
            size: (560, 360),
            ..Default::default()
        },
        ..Default::default()
    };
    run(&mut app, options)
}

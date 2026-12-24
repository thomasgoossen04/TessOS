//! File dialogs: what to ask for (`FileDialog`), the dialog while it is open (`FileDialogHandle`)
//! and `Cx::open_dialog`. The platform's part is in `sys/`. See `docs/ui/dialogs.md`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::cx::{self, Cx};

/// A dialog of the desktop in which the user chooses files, a folder or where to save; opened with
/// [`Cx::open_dialog`]. An empty field leaves its part to the desktop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDialog {
    pub kind: FileDialogKind,
    pub title: String,
    /// The text of the button that accepts the choice.
    pub accept_label: String,
    /// The folder the dialog shows first.
    pub start_folder: Option<PathBuf>,
    /// The suggested name of the file, for [`FileDialogKind::SaveFile`].
    pub file_name: String,
    /// What the user can narrow the list of files to. The first is chosen at the start.
    pub filters: Vec<FileFilter>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileDialogKind {
    #[default]
    OpenFile,
    /// One file or more.
    OpenFiles,
    OpenFolder,
    /// A path to write to, which may exist: the dialog asks before it returns that of a file.
    SaveFile,
}

/// The files that match any of `patterns` or `mime_types`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFilter {
    /// What the user sees, such as `Images`.
    pub name: String,
    /// Case-sensitive globs on the file name, such as `*.png`.
    pub patterns: Vec<String>,
    /// Such as `image/png` or `image/*`.
    pub mime_types: Vec<String>,
}

g1_core::error! {
    /// Why a file dialog gave no answer. That the user cancelled is not an error.
    #[derive(Clone, PartialEq, Eq)]
    pub enum DialogError {
        /// The platform has no file dialogs in g1.
        Unsupported => "file dialogs are not supported on this platform",
        /// No dialog opened, such as on a desktop without a service for it.
        Unavailable { message: String } => "no file dialog is available: {message}",
        /// The dialog opened, but ended without an answer from the user.
        Failed { message: String } => "the file dialog ended without an answer: {message}",
    }
}

/// `None` when the user cancelled, and at least one path otherwise.
pub(crate) type Answer = Result<Option<Vec<PathBuf>>, DialogError>;

/// A dialog that is open. Dropping it closes the dialog.
pub struct FileDialogHandle {
    /// Gone once the answer was given.
    pub(crate) answer: Option<Receiver<Answer>>,
    pub(crate) dropped: Arc<AtomicBool>,
}

impl FileDialogHandle {
    /// A dialog that is over before it opened.
    pub(crate) fn failed(error: DialogError) -> FileDialogHandle {
        let (sender, answer) = std::sync::mpsc::channel();
        let _ = sender.send(Err(error));
        FileDialogHandle {
            answer: Some(answer),
            dropped: Arc::default(),
        }
    }

    /// The answer, once: the chosen paths, or `Ok(None)` when the user cancelled. `None` while the
    /// dialog is open and after the answer was given.
    pub fn poll(&mut self) -> Option<Result<Option<Vec<PathBuf>>, DialogError>> {
        let answer = match self.answer.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(DialogError::Failed {
                message: "its thread stopped".into(),
            }),
        };
        self.answer = None;
        Some(answer)
    }
}

impl Drop for FileDialogHandle {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
    }
}

impl Cx {
    /// Opens a file dialog over the window and returns at once. Keep the handle and call
    /// [`FileDialogHandle::poll`] every frame; the answer wakes the app.
    pub fn open_dialog(&mut self, dialog: FileDialog) -> FileDialogHandle {
        let parent = cx::with(|s| s.parent_window.clone()).unwrap_or_default();
        crate::sys::open_dialog(dialog, parent, self.waker())
    }
}

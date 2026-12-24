//! File dialogs where g1 has none: each answers at once that the platform is unsupported.

use crate::cx::Waker;
use crate::dialog::{DialogError, FileDialog, FileDialogHandle};

pub(crate) fn open_dialog(_: FileDialog, _parent: String, waker: Waker) -> FileDialogHandle {
    waker.wake();
    FileDialogHandle::failed(DialogError::Unsupported)
}

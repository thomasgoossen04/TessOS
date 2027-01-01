//! No window system backend: opening a window fails with an error that says so.

use std::time::Duration;

use crate::error::{Error, Result};
use crate::window::{Cursor, DropAction, Event, FileDrag, NativeWindow, WindowOptions};

pub(crate) struct Window;

#[derive(Clone)]
pub(crate) struct Waker;

impl Waker {
    pub(crate) fn wake(&self) {}
}

impl Window {
    pub(crate) fn open(_: &WindowOptions) -> Result<Window> {
        Err(Error::Window {
            message: "this platform has no window backend".into(),
        })
    }

    pub(crate) fn poll_events(&mut self, _: &mut Vec<Event>) -> Result<()> {
        Ok(())
    }

    pub(crate) fn wait_events(&mut self, _: &mut Vec<Event>, _: Duration) -> Result<()> {
        Ok(())
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (0, 0)
    }

    pub(crate) fn scale(&self) -> f32 {
        1.0
    }

    pub(crate) fn set_title(&mut self, _: &str) {}

    pub(crate) fn set_cursor(&mut self, _: Cursor) {}

    pub(crate) fn set_blur_behind(&mut self, _: bool) {}

    pub(crate) fn set_input_region(&mut self, _: Option<[i32; 4]>) {}

    pub(crate) fn waker(&self) -> Waker {
        Waker
    }

    pub(crate) fn set_clipboard(&mut self, _: &str) {}

    pub(crate) fn start_drag(&mut self, _: &FileDrag) -> bool {
        false
    }
    pub(crate) fn accept_files(&mut self, _: Option<DropAction>) {}

    pub(crate) fn clipboard(&mut self) -> Option<String> {
        None
    }

    pub(crate) fn portal_handle(&mut self) -> Option<String> {
        None
    }

    pub(crate) fn request_frame(&mut self) {}

    pub(crate) fn frame_ready(&self) -> bool {
        true
    }

    pub(crate) fn native_window(&self) -> NativeWindow {
        unreachable!("a window of this backend cannot be opened")
    }
}

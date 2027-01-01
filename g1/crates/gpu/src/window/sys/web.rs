//! The canvas of a web page as a window: something to make a surface for. Its events, title and
//! pointer are the business of the page's script, so none arrive here.

use std::sync::Arc;
use std::time::Duration;

use crate::error::Result;
use crate::sys::{canvas_height, canvas_width};
use crate::window::{
    Cursor, DropAction, Event, FileDrag, NativeHandle, NativeWindow, WindowOptions,
};

pub(crate) struct Window {
    transparent: bool,
}

#[derive(Clone)]
pub(crate) struct Waker;

impl Waker {
    pub(crate) fn wake(&self) {}
}

impl Window {
    pub(crate) fn open(options: &WindowOptions) -> Result<Window> {
        Ok(Window {
            transparent: options.transparent,
        })
    }

    pub(crate) fn poll_events(&mut self, _: &mut Vec<Event>) -> Result<()> {
        Ok(())
    }

    pub(crate) fn wait_events(&mut self, _: &mut Vec<Event>, _: Duration) -> Result<()> {
        Ok(())
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (canvas_width(), canvas_height())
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
        NativeWindow {
            handle: NativeHandle::Canvas,
            size: self.size(),
            transparent: self.transparent,
            keep_alive: Arc::new(()),
        }
    }
}

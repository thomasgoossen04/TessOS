//! Work off the UI thread: every command and file the pages read or change runs on a thread of
//! its own, which wakes the window when it is done.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use g1::ui::Waker;

pub(crate) struct Work {
    /// The owner's home; `None` in simulation, where nothing on the system changes.
    pub(crate) home: Option<PathBuf>,
    pub(crate) waker: Waker,
}

impl Work {
    pub(crate) fn simulated(&self) -> bool {
        self.home.is_none()
    }

    /// Runs `job` on a thread; its result arrives through the receiver.
    pub(crate) fn spawn<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Receiver<T> {
        let (send, receive) = channel();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            drop(send.send(job()));
            waker.wake();
        });
        receive
    }
}

/// A job that may be running.
pub(crate) trait Job<T> {
    /// The result once it is there. A finished or failed job is taken out.
    fn poll(&mut self) -> Option<T>;
}

impl<T> Job<T> for Option<Receiver<T>> {
    fn poll(&mut self) -> Option<T> {
        let result = match self.as_ref()?.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        *self = None;
        result
    }
}

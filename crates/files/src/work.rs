//! Work off the UI thread. A job runs on a thread and hands back a change to the window, which the
//! next frame makes.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use g1::Mutex;
use g1::ui::{Cx, Waker};

use crate::view::Files;

type Change = Box<dyn FnOnce(&mut Files, &mut Cx) + Send>;

/// Where a job hands its changes to.
#[derive(Clone)]
pub(crate) struct Reply {
    changes: Sender<Change>,
    waker: Arc<Mutex<Waker>>,
}

impl Reply {
    /// False once the window is gone.
    pub(crate) fn send(&self, change: impl FnOnce(&mut Files, &mut Cx) + Send + 'static) -> bool {
        let sent = self.changes.send(Box::new(change)).is_ok();
        self.wake();
        sent
    }

    pub(crate) fn wake(&self) {
        self.waker.lock().wake();
    }
}

pub(crate) struct Work {
    pub(crate) reply: Reply,
    changes: Receiver<Change>,
    awake: bool,
}

impl Work {
    pub(crate) fn new() -> Work {
        let (send, changes) = channel();
        Work {
            reply: Reply {
                changes: send,
                waker: Arc::new(Mutex::new(Waker::default())),
            },
            changes,
            awake: false,
        }
    }

    pub(crate) fn run(&self, job: impl FnOnce(&Reply) + Send + 'static) {
        let reply = self.reply.clone();
        std::thread::spawn(move || job(&reply));
    }

    /// The changes made since the last frame.
    pub(crate) fn take(&mut self, cx: &Cx) -> Vec<Change> {
        if !self.awake {
            self.awake = true;
            *self.reply.waker.lock() = cx.waker();
        }
        self.changes.try_iter().collect()
    }
}

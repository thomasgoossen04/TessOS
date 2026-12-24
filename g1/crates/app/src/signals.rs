//! Requests from the system to stop or reload, received as values.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use crate::{Error, sys};

/// What the system asks of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Ctrl+C: `SIGINT`, or Ctrl+C and Ctrl+Break on Windows.
    Interrupt,
    /// `SIGTERM`, or on Windows the console closing, logoff and shutdown.
    Terminate,
    /// `SIGHUP`: read the settings again. Never sent on Windows.
    Reload,
}

/// The signals of the process. While it listens, the first `Interrupt` and `Terminate` no longer
/// end the program, which has to do so itself; a second one ends it at once.
pub struct Signals {
    receiver: Receiver<Signal>,
}

impl Signals {
    /// Starts listening; once per process. A signal the program was started to ignore, as under
    /// `nohup`, stays ignored, and `SIGHUP` keeps ending a program whose stderr is a terminal.
    pub fn listen() -> Result<Signals, Error> {
        static LISTENING: AtomicBool = AtomicBool::new(false);
        if LISTENING.swap(true, Ordering::SeqCst) {
            return Err(Error::AlreadyListening);
        }
        let (sender, receiver) = channel();
        sys::listen(sender).map_err(|cause| Error::Signals { cause })?;
        Ok(Signals { receiver })
    }

    /// Blocks until a signal arrives.
    pub fn wait(&self) -> Signal {
        self.receiver
            .recv()
            .expect("the sender lives as long as the process")
    }

    /// Blocks for at most `timeout`, which makes it the pause of a main loop.
    pub fn wait_timeout(&self, timeout: Duration) -> Option<Signal> {
        self.receiver.recv_timeout(timeout).ok()
    }

    /// A signal that already arrived.
    pub fn try_next(&self) -> Option<Signal> {
        self.receiver.try_recv().ok()
    }
}

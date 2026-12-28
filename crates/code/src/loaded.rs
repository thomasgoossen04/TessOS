//! Something read on a thread for a view: it asks for it in every frame, and shows the last one until
//! the one it asks for is there.

use g1::uic::tr;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use g1::ui::Waker;

type Answer<T> = Result<T, String>;

pub(crate) struct Loaded<K, T> {
    /// What was asked for and what came of it.
    now: Option<(K, Answer<T>)>,
    running: Option<(K, Receiver<Answer<T>>)>,
}

impl<K, T> Default for Loaded<K, T> {
    fn default() -> Loaded<K, T> {
        Loaded {
            now: None,
            running: None,
        }
    }
}

impl<K: PartialEq, T: Send + 'static> Loaded<K, T> {
    /// Asks for `key`, which `read` gets. It runs once for a key, after what runs already. Without a
    /// waker it runs right here.
    pub(crate) fn want(
        &mut self,
        waker: Option<&Waker>,
        key: K,
        read: impl FnOnce() -> Answer<T> + Send + 'static,
    ) {
        self.poll();
        if self.running.is_some() || self.now.as_ref().is_some_and(|(now, _)| *now == key) {
            return;
        }
        let Some(waker) = waker.cloned() else {
            self.now = Some((key, read()));
            return;
        };
        let (send, receive) = mpsc::channel();
        self.running = Some((key, receive));
        std::thread::spawn(move || {
            drop(send.send(read()));
            waker.wake();
        });
    }

    fn poll(&mut self) {
        let Some((_, receive)) = &self.running else {
            return;
        };
        let answer = match receive.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(tr!("The reading stopped.")),
            Ok(answer) => answer,
        };
        if let Some((key, _)) = self.running.take() {
            self.now = Some((key, answer));
        }
    }

    /// The last answer and what it is for.
    pub(crate) fn get(&self) -> Option<(&K, Result<&T, &str>)> {
        let (key, answer) = self.now.as_ref()?;
        Some((key, answer.as_ref().map_err(String::as_str)))
    }

    pub(crate) fn value_mut(&mut self) -> Option<&mut T> {
        self.now.as_mut()?.1.as_mut().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_read_once_and_the_old_answer_stays_until_the_next() {
        let mut loaded = Loaded::default();
        loaded.want(None, 1, || Ok("one"));
        loaded.want(None, 1, || panic!("read already"));
        assert_eq!(loaded.get(), Some((&1, Ok(&"one"))));

        let (go, wait) = mpsc::channel::<()>();
        let waker = Waker::default();
        loaded.want(Some(&waker), 2, move || {
            assert!(wait.recv().is_err());
            Ok("two")
        });
        loaded.want(Some(&waker), 3, || panic!("two is running"));
        assert_eq!(loaded.get(), Some((&1, Ok(&"one"))));
        drop(go);
        while loaded.get() == Some((&1, Ok(&"one"))) {
            std::thread::yield_now();
            loaded.want(Some(&waker), 2, || panic!("read already"));
        }
        assert_eq!(loaded.get(), Some((&2, Ok(&"two"))));
    }
}

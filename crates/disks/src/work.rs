//! Everything that waits, off the UI thread: watching the drives, changing them and counting folders.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use g1::dbus::Connection;
use g1::ui::Waker;
use g1::uic::tr;
use tess_disks::udisks::{UDISKS, call, number, options, props, read};

use crate::model::{self, Disk, Real};
use crate::usage::{self, Progress, Tree};

/// How often the free space is measured.
const EVERY: Duration = Duration::from_secs(5);
/// How often a drive is asked for its wear.
const WEAR_EVERY: Duration = Duration::from_secs(120);

pub(crate) type Drives = Result<Vec<Disk>, String>;

/// Runs `job` on a thread; its result arrives through the receiver.
pub(crate) fn spawn<T: Send + 'static>(
    waker: &Waker,
    job: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (send, receive) = channel();
    let waker = waker.clone();
    std::thread::spawn(move || {
        drop(send.send(job()));
        waker.wake();
    });
    receive
}

/// The drives now and whenever they change, until the receiver is gone.
pub(crate) fn watch(waker: &Waker) -> Receiver<Drives> {
    let (send, receive) = channel();
    let waker = waker.clone();
    std::thread::spawn(move || {
        let mut wear = Wear::default();
        loop {
            let error = follow(&mut wear, &mut |drives| {
                let there = send.send(Ok(drives)).is_ok();
                waker.wake();
                there
            });
            let Err(error) = error else {
                return;
            };
            if send.send(Err(error)).is_err() {
                return;
            }
            waker.wake();
            std::thread::sleep(EVERY);
        }
    });
    receive
}

fn follow(wear: &mut Wear, changed: &mut dyn FnMut(Vec<Disk>) -> bool) -> Result<(), String> {
    let text = |e: g1::dbus::Error| tr!("The disk service (udisks2) doesn't answer: {e}", e = e);
    let mut bus = Connection::system().map_err(text)?;
    bus.add_match(&format!("type='signal',sender='{UDISKS}'"))
        .map_err(text)?;
    let mut last = None;
    loop {
        let mut now = model::disks(&read(&mut bus).map_err(text)?, &Real);
        wear.fill(&mut now);
        if last.as_ref() != Some(&now) {
            last = Some(now.clone());
            if !changed(now) {
                return Ok(());
            }
        }
        // A change sends many signals; one look after them is enough.
        if bus.receive_timeout(EVERY).is_ok() {
            let settled = Instant::now() + Duration::from_secs(1);
            while Instant::now() < settled
                && bus.receive_timeout(Duration::from_millis(150)).is_ok()
            {}
        }
    }
}

/// The wear of NVMe drives, which only comes when asked for.
#[derive(Default)]
struct Wear {
    read_at: Option<Instant>,
    /// Percent used and bytes written, by drive.
    known: BTreeMap<String, (u64, u64)>,
}

impl Wear {
    fn fill(&mut self, disks: &mut [Disk]) {
        let nvme = |d: &&mut Disk| d.health.is_some() && d.device.starts_with("/dev/nvme");
        let again = self.read_at.is_none_or(|at| at.elapsed() >= WEAR_EVERY);
        if again {
            self.read_at = Some(Instant::now());
        }
        for disk in disks.iter_mut().filter(nvme) {
            if again || !self.known.contains_key(&disk.drive) {
                let quiet = g1::dbus::Value::Bool(true);
                let body = [options(vec![("auth.no_user_interaction", quiet)])];
                let reply = call(&disk.drive, "NVMe.Controller", "SmartGetAttributes", &body);
                let facts = reply.ok().and_then(|r| r.first().map(props));
                let facts = facts.unwrap_or_default();
                let of = (
                    number(&facts, "percent_used"),
                    number(&facts, "total_data_written"),
                );
                self.known.insert(disk.drive.clone(), of);
            }
            if let (Some(health), Some((worn, written))) =
                (&mut disk.health, self.known.get(&disk.drive))
                && *written > 0
            {
                health.worn = Some(*worn);
                health.written = Some(*written);
            }
        }
    }
}

/// A count of the folders of a drive, stopped when it is dropped.
pub(crate) struct Scan {
    pub(crate) progress: Arc<Progress>,
    pub(crate) done: Receiver<Option<Tree>>,
}

impl Scan {
    pub(crate) fn start(waker: &Waker, root: PathBuf) -> Scan {
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        Scan {
            done: spawn(waker, move || usage::scan(&root, &shared)),
            progress,
        }
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.progress.stop.store(true, Ordering::Relaxed);
    }
}

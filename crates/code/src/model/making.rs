//! What Blender is busy with, for the owner to see and stop.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use g1::uic::tr;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// A script changes the model.
    Building,
    Preparing,
    /// How much of it is done, from 0 to 1.
    Rendering(f32),
    /// Reads the shape of what the picture shows.
    Reading,
    Drawing,
}

/// A change or a picture of a model that is being made.
#[derive(Debug, Clone)]
pub struct Making {
    id: u64,
    pub model: PathBuf,
    /// The picture, or nothing while a script runs.
    pub picture: Option<PathBuf>,
    pub step: Step,
    pub since: Instant,
    stopped: bool,
}

static ALL: Mutex<Vec<Making>> = Mutex::new(Vec::new());

fn all() -> MutexGuard<'static, Vec<Making>> {
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Everything that is being made now, oldest first.
pub fn making() -> Vec<Making> {
    all().clone()
}

impl Making {
    pub fn stop(&self) {
        for made in all().iter_mut().filter(|made| made.id == self.id) {
            made.stopped = true;
        }
    }

    /// Whether it is about this file.
    pub fn is_of(&self, file: &Path) -> bool {
        self.model == file || self.picture.as_deref() == Some(file)
    }

    /// What it is doing, for the owner.
    pub fn says(&self) -> String {
        let seconds = self.since.elapsed().as_secs();
        let time = format!("{}:{:02}", seconds / 60, seconds % 60);
        match self.step {
            Step::Building => tr!("Changing the model, {time}", time = time),
            Step::Preparing => tr!("Setting up the picture, {time}", time = time),
            Step::Rendering(share) => tr!(
                "Rendering, {share}% done, {time}",
                share = (share * 100.0) as u32,
                time = time
            ),
            Step::Reading => tr!("Reading the shape, {time}", time = time),
            Step::Drawing => tr!("Drawing, {time}", time = time),
        }
    }
}

/// Keeps it on the list for as long as it is there.
pub(crate) struct Busy(u64);

impl Busy {
    pub(crate) fn new(model: &Path, picture: Option<&Path>, step: Step) -> Busy {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        all().push(Making {
            id,
            model: model.to_owned(),
            picture: picture.map(Path::to_owned),
            step,
            since: Instant::now(),
            stopped: false,
        });
        Busy(id)
    }

    pub(crate) fn step(&self, step: Step) {
        for made in all().iter_mut().filter(|made| made.id == self.0) {
            made.step = step;
        }
    }

    /// Takes a line that Blender printed.
    pub(crate) fn heard(&self, line: &str) {
        let Some(said) = line.strip_prefix("step: ") else {
            return;
        };
        if let Some((_, count)) = said.split_once("Sample ") {
            let mut numbers = count.split(|c: char| !c.is_ascii_digit());
            let mut next = || numbers.next()?.parse::<f32>().ok();
            if let (Some(at), Some(of)) = (next(), next())
                && of > 0.0
            {
                self.step(Step::Rendering((at / of).min(1.0)));
            }
        } else if said == "rendering" {
            self.step(Step::Rendering(0.0));
        } else if said.starts_with("reading") {
            self.step(Step::Reading);
        }
    }

    pub(crate) fn is_stopped(&self) -> bool {
        all().iter().any(|made| made.id == self.0 && made.stopped)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        all().retain(|made| made.id != self.0);
    }
}

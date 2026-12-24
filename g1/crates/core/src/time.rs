//! `Stopwatch` and `time!`: measuring how long code takes, for quick profiling.

use std::time::{Duration, Instant};

/// Measures time from when it was started.
///
/// ```
/// let watch = g1_core::Stopwatch::start();
/// let sum: u64 = (0..1000).sum();
/// assert!(watch.elapsed_ms() >= 0.0 && sum > 0);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Stopwatch {
    start: Instant,
}

impl Stopwatch {
    pub fn start() -> Stopwatch {
        Stopwatch {
            start: Instant::now(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// The elapsed time in milliseconds, with fractions.
    pub fn elapsed_ms(&self) -> f64 {
        self.elapsed().as_secs_f64() * 1000.0
    }

    /// Returns the time since the start (or the previous lap) and starts again from now.
    pub fn lap(&mut self) -> Duration {
        let now = Instant::now();
        let lap = now - self.start;
        self.start = now;
        lap
    }
}

/// Runs an expression, prints `label: 1.234 ms` to stderr and returns the expression's value.
///
/// ```
/// let sum = g1_core::time!("sum", (0..1000u64).sum::<u64>());
/// assert_eq!(sum, 499_500);
/// ```
#[macro_export]
macro_rules! time {
    ($label:expr, $body:expr $(,)?) => {{
        let __g1_watch = $crate::Stopwatch::start();
        let __g1_value = $body;
        $crate::__report_time($label, __g1_watch.elapsed());
        __g1_value
    }};
}

#[doc(hidden)]
#[expect(
    clippy::print_stderr,
    reason = "printing the time is what time! is for"
)]
pub fn report(label: &str, elapsed: Duration) {
    eprintln!("{label}: {:.3} ms", elapsed.as_secs_f64() * 1000.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lap_restarts_the_watch() {
        let mut watch = Stopwatch::start();
        std::thread::sleep(Duration::from_millis(5));
        let first = watch.lap();
        assert!(first >= Duration::from_millis(5));
        assert!(watch.elapsed() < first);
    }
}

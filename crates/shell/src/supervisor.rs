//! Which widgets should run, and keeping exactly those running.

use crate::config::{Monitor, Widget};
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tess_shell::{OPTION, SECTION, SHELL, TOGGLE_SOCK};

/// A widget on one monitor, or on the one the compositor picks.
type Key = (String, Option<String>);

/// What a widget is started with. A widget whose spec changes is started again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) program: String,
    pub(crate) environment: Vec<(String, String)>,
}

/// Path for a persistent widget's toggle socket.
pub(crate) fn toggle_socket_for(section: &str) -> Option<std::path::PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    Some(std::path::Path::new(&runtime).join(format!("tess-widget-{display}-{section}.sock")))
}

/// The widgets to run with `monitors` connected. `toggled` holds the sections whose visibility is
/// the opposite of what the config says. Only widgets without live reload depend on the theme.
pub(crate) fn wanted(
    widgets: &[Widget],
    monitors: &[String],
    toggled: &BTreeSet<String>,
    theme: &str,
) -> BTreeMap<Key, Spec> {
    let mut wanted = BTreeMap::new();
    for widget in widgets {
        if widget.hidden != toggled.contains(&widget.name) {
            continue;
        }
        let on: Vec<Option<&String>> = match &widget.monitor {
            Monitor::All => monitors.iter().map(Some).collect(),
            Monitor::Any => vec![None],
            Monitor::Named(name) => monitors.iter().filter(|m| *m == name).map(Some).collect(),
        };
        for monitor in on {
            let mut placement = widget.placement.clone();
            placement.monitor = monitor.cloned();
            let mut environment = placement.environment();
            environment.push((SHELL.into(), "1".into()));
            environment.push((SECTION.into(), widget.name.clone()));
            if !matches!(
                widget.widget.as_str(),
                "bar" | "clock" | "desktop" | "search" | "chat"
            ) {
                environment.push(("TESS_THEME".into(), theme.into()));
            }
            if widget.persistent
                && let Some(sock) = toggle_socket_for(&widget.name)
            {
                environment.push((TOGGLE_SOCK.into(), sock.display().to_string()));
            }
            environment.extend(widget.options.iter().map(|(key, value)| {
                (
                    format!("{OPTION}{}", key.to_ascii_uppercase()),
                    value.clone(),
                )
            }));
            let spec = Spec {
                program: format!("tess-{}", widget.widget),
                environment,
            };
            wanted.insert((widget.name.clone(), monitor.cloned()), spec);
        }
    }
    wanted
}

/// How a widget that keeps ending is started again: later each time, and then not at all until
/// its spec changes.
#[derive(Debug, Default)]
struct Restarts {
    quick: u32,
}

/// A run at least this long was no failure to start.
const STEADY: Duration = Duration::from_secs(60);
const ATTEMPTS: u32 = 5;
/// A widget that ran this long and closed without an error did so to start again, as the bar does
/// when its size or place changes.
const RESTART: Duration = Duration::from_secs(1);

impl Restarts {
    /// How long to wait before the next start, or `None` to give up.
    fn after(&mut self, ran: Duration) -> Option<Duration> {
        self.quick = if ran < STEADY { self.quick + 1 } else { 0 };
        (self.quick < ATTEMPTS).then(|| Duration::from_secs(1 << self.quick.saturating_sub(1)))
    }
}

struct Running {
    spec: Spec,
    child: Option<Child>,
    started: Instant,
    /// When to start it, while it has no process; `None` once given up.
    due: Option<Instant>,
    restarts: Restarts,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            // Both fail only for a process that is already gone.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Default)]
pub(crate) struct Supervisor {
    running: BTreeMap<Key, Running>,
}

impl Supervisor {
    /// True when at least one child process is currently alive for `section`.
    pub(crate) fn is_running(&self, section: &str) -> bool {
        self.running
            .iter()
            .any(|((name, _), running)| name == section && running.child.is_some())
    }

    /// Stops what is no longer wanted or changed, and takes on what is new.
    pub(crate) fn want(&mut self, wanted: BTreeMap<Key, Spec>) {
        self.running
            .retain(|key, running| wanted.get(key) == Some(&running.spec));
        for (key, spec) in wanted {
            self.running.entry(key).or_insert_with(|| Running {
                spec,
                child: None,
                started: Instant::now(),
                due: Some(Instant::now()),
                restarts: Restarts::default(),
            });
        }
    }

    /// Starts what is due and notes what ended. Returns the sections of widgets that closed
    /// themselves, which is how one that was toggled open is closed for good.
    pub(crate) fn tend(&mut self, toggled: &BTreeSet<String>, theme: &str) -> Vec<String> {
        let mut closed = Vec::new();
        for ((name, _), running) in &mut self.running {
            if let Some(child) = &mut running.child {
                let Ok(Some(status)) = child.try_wait() else {
                    continue;
                };
                running.child = None;
                if status.success() && toggled.contains(name) {
                    running.due = None;
                    closed.push(name.clone());
                    continue;
                }
                let ran = running.started.elapsed();
                if status.success() && ran >= RESTART {
                    running.restarts = Restarts::default();
                    running.due = Some(Instant::now());
                } else {
                    report(&running.spec.program, &format!("ended: {status}"));
                    running.after_an_end(ran);
                }
            }
            if running.due.is_some_and(|due| due <= Instant::now()) {
                running.started = Instant::now();
                match spawn(&running.spec, theme) {
                    Ok(child) => {
                        running.child = Some(child);
                        running.due = None;
                    }
                    Err(e) => {
                        report(&running.spec.program, &format!("can't start: {e}"));
                        running.after_an_end(Duration::ZERO);
                    }
                }
            }
        }
        closed
    }
}

impl Running {
    fn after_an_end(&mut self, ran: Duration) {
        self.due = self.restarts.after(ran).map(|wait| Instant::now() + wait);
        if self.due.is_none() {
            report(&self.spec.program, "keeps ending; left closed");
        }
    }
}

#[allow(clippy::print_stderr)]
fn report(program: &str, what: &str) {
    eprintln!("tess-shell: {program} {what}");
}

fn spawn(spec: &Spec, theme: &str) -> std::io::Result<Child> {
    Command::new(&spec.program)
        .env("TESS_THEME", theme)
        .envs(spec.environment.iter().map(|(k, v)| (k, v)))
        // Closes when the shell ends, which tells the widget to end too.
        .stdin(Stdio::piped())
        .spawn()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse;

    fn keys(wanted: &BTreeMap<Key, Spec>) -> Vec<String> {
        wanted
            .keys()
            .map(|(name, monitor)| format!("{name}@{}", monitor.as_deref().unwrap_or("any")))
            .collect()
    }

    #[test]
    fn each_monitor_gets_its_own() {
        let (widgets, _) = parse(
            "[every]\n[one]\nmonitor = DP-2\n[free]\nmonitor = any\n[gone]\nmonitor = HDMI-1\n\
             [launcher]\nmonitor = any\nhidden = true\n",
        );
        let monitors = ["DP-1".to_string(), "DP-2".to_string()];
        let none = BTreeSet::new();
        assert_eq!(
            keys(&wanted(&widgets, &monitors, &none, "")),
            ["every@DP-1", "every@DP-2", "free@any", "one@DP-2"]
        );
        let toggled = BTreeSet::from(["launcher".to_string(), "every".to_string()]);
        assert_eq!(
            keys(&wanted(&widgets, &monitors, &toggled, "")),
            ["free@any", "launcher@any", "one@DP-2"]
        );
    }

    #[test]
    fn only_widgets_without_live_reload_restart_on_a_theme_change() {
        let spec = |config: &str, theme: &str| {
            wanted(&parse(config).0, &["DP-1".into()], &BTreeSet::new(), theme)
        };
        let clock = spec("[clock]\n", "a");
        assert_eq!(clock, spec("# moved nothing\n[clock]\n", "a"));
        assert_ne!(clock, spec("[clock]\nanchor = top\n", "a"));
        let live = "[clock]\n[search]\n[tess]\nwidget = chat\n[taskbar]\nwidget = bar\n";
        assert_eq!(spec(live, "a"), spec(live, "b"));
        assert_ne!(spec("[custom]", "a"), spec("[custom]", "b"));
    }

    #[test]
    fn a_crashing_widget_waits_longer_and_is_given_up() {
        let mut restarts = Restarts::default();
        let waits: Vec<_> = std::iter::from_fn(|| restarts.after(Duration::ZERO))
            .map(|wait| wait.as_secs())
            .collect();
        assert_eq!(waits, [1, 2, 4, 8]);
        assert_eq!(restarts.after(STEADY), Some(Duration::from_secs(1)));
    }

    #[test]
    fn a_widget_that_closes_to_start_again_is_never_given_up() {
        let mut supervisor = Supervisor::default();
        let key = ("true".to_string(), None);
        let spec = Spec {
            program: "true".into(),
            environment: Vec::new(),
        };
        supervisor.want(BTreeMap::from([(key.clone(), spec)]));
        for _ in 0..ATTEMPTS * 2 {
            supervisor.tend(&BTreeSet::new(), "");
            let running = supervisor.running.get_mut(&key).expect("running");
            let child = running.child.as_mut().expect("started at once");
            child.wait().expect("ended");
            running.started = Instant::now()
                .checked_sub(RESTART)
                .expect("a clock past its start");
        }
    }

    #[test]
    fn a_widget_is_started_and_stopped_with_the_wish_for_it() {
        let mut supervisor = Supervisor::default();
        let spec = Spec {
            program: "cat".into(),
            environment: Vec::new(),
        };
        let key = ("cat".to_string(), None);
        supervisor.want(BTreeMap::from([(key.clone(), spec)]));
        supervisor.tend(&BTreeSet::new(), "");
        let id = supervisor.running[&key].child.as_ref().expect("child").id();
        assert!(std::path::Path::new(&format!("/proc/{id}")).exists());
        supervisor.want(BTreeMap::new());
        assert!(!std::path::Path::new(&format!("/proc/{id}")).exists());
    }
}

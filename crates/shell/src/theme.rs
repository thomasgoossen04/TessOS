//! Wake a widget when Settings replaces the owner's theme file.

use g1::fs::Watcher;
use g1::ui::{Cx, Waker};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tess_ui::Appearance;

/// One per open view. Dropping the view releases its watch and window waker.
#[derive(Default)]
pub struct ThemeWatch {
    changed: Option<Arc<AtomicBool>>,
}

impl ThemeWatch {
    /// Call before applying the theme each frame, including the first after reopening.
    pub fn refresh(&mut self, cx: &mut Cx, look: &mut Appearance) {
        if self.changed.is_none() {
            self.changed = std::env::var_os("HOME").and_then(|home| {
                watch(
                    PathBuf::from(home).join(".config/tessos/theme.conf"),
                    cx.waker(),
                )
            });
        }
        let Some(changed) = &self.changed else {
            *look = Appearance::load();
            cx.request_redraw_after(Duration::from_secs(1));
            return;
        };
        if changed.swap(false, Ordering::Acquire) {
            *look = Appearance::load();
        }
    }
}

fn watch(path: PathBuf, wake: Waker) -> Option<Arc<AtomicBool>> {
    let mut watcher = Watcher::new(&path)
        .or_else(|_| Watcher::new(path.parent().expect("theme directory")))
        .ok()?;
    let changed = Arc::new(AtomicBool::new(true));
    let active = Arc::downgrade(&changed);
    std::thread::spawn(move || {
        while active.strong_count() > 0 {
            match watcher.wait_timeout(Duration::from_secs(1)) {
                Ok(Some(event)) if event.path == path => {
                    let Some(flag) = active.upgrade() else { break };
                    if !flag.swap(true, Ordering::Release) {
                        wake.wake();
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    Some(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn creation_and_atomic_icon_changes_wake_an_idle_view() {
        let dir = std::env::temp_dir().join(format!("tess-widget-theme-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("config directory");
        let path = dir.join("theme.conf");
        for icons in ["thin", "pixel", "bold"] {
            let (tx, rx) = mpsc::channel();
            let wake = Waker::new(move || {
                let _ = tx.send(());
            });
            let changed = watch(path.clone(), wake).expect("watch");
            assert!(changed.swap(false, Ordering::Acquire));
            g1::fs::write_atomic(&path, format!("icons={icons}\n").as_bytes()).expect("theme");
            rx.recv_timeout(Duration::from_secs(3)).expect("redraw");
            assert!(changed.swap(false, Ordering::Acquire));
        }
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}

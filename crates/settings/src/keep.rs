//! `tess-settings --keep-compositor`: a small window that asks whether to stay with Tess Compositor.
//! `tess-greeter session` goes back to Hyprland by itself if nobody answers, so a screen that shows
//! nothing never stays.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use g1::ui::{AppOptions, Cx, Element, LinuxOptions, View, WindowOptions, column, row};
use g1::uic::{Tone, banner, btn_primary, btn_secondary, heading, muted, tr};
use tess_ui::Appearance;

use crate::compositor::{HYPRLAND, PACKAGE, switch};
use crate::work::{Job, Work};

/// Says when the trial ends, in seconds since 1970.
const TRIAL: &str = "TESS_TRIAL";

struct Keep {
    look: Appearance,
    work: Work,
    until: Duration,
    going: Option<Receiver<Result<(), String>>>,
    error: String,
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// Tells `tess-greeter session` that the owner saw the screen and wants to stay.
fn keep() -> Result<(), String> {
    let runtime =
        std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| tr!("XDG_RUNTIME_DIR isn't set"))?;
    let file = PathBuf::from(runtime).join("tess-session-keep");
    std::fs::write(&file, format!("{PACKAGE}\n")).map_err(|e| {
        tr!(
            "can't write {file}: {error}",
            file = file.display(),
            error = e
        )
    })
}

impl View for Keep {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.work.waker = cx.waker();
        tess_ui::use_theme(cx, self.look.theme());
        if let Some(Err(problem)) = self.going.poll() {
            self.error = problem;
        }
        let left = self.until.saturating_sub(now()).as_secs();
        cx.request_redraw_after(Duration::from_millis(250));
        let stay = btn_primary(&tr!("Keep Tess Compositor")).id("keep-stay");
        let back = btn_secondary(&tr!("Back to Hyprland")).id("keep-back");
        if stay.clicked() {
            match keep() {
                Ok(()) => cx.close(),
                Err(problem) => self.error = problem,
            }
        } else if back.clicked()
            && self.going.is_none()
            && let Some(home) = self.work.home.clone()
        {
            self.going = Some(self.work.spawn(move || switch(HYPRLAND, &home)));
        }
        let mut page = column()
            .padding(24.0)
            .gap(12.0)
            .child(heading(&tr!("Keep Tess Compositor?"), 3))
            .child(muted(&tr!(
                "Your session goes back to Hyprland in {left} s unless you keep it. That closes \
                 your apps.",
                left = left
            )));
        if !self.error.is_empty() {
            page = page.child(banner(&self.error, Tone::Danger, None));
        }
        page.child(row().gap(8.0).child(back).child(stay))
    }
}

pub(crate) fn run(home: PathBuf, look: Appearance) -> Result<(), String> {
    let end = std::env::var(TRIAL).ok().and_then(|end| end.parse().ok());
    let mut view = Keep {
        look,
        work: Work {
            home: Some(home),
            waker: Default::default(),
        },
        until: Duration::from_secs(end.ok_or("There is no compositor to decide about.")?),
        going: None,
        error: String::new(),
    };
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("Keep Tess Compositor?").to_string(),
            size: (460, 200),
            linux: LinuxOptions {
                app_id: "tess-keep-compositor".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut view, options).map_err(|e| e.to_string())
}

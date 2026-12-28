//! The AI button's popup while the AI isn't running: what the model is doing, and starting it.

use super::{Outcome, caption, glyph, launch, menu_row, note, title};
use crate::desktop::StartAi;
use crate::system;
use g1::ui::{Element, Waker, column, div};
use g1::uic::{ThemeColors, Tone, UiIcon, progress_bar, tr};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use tess_strata::status::{Phase, Status};

struct Ai {
    status: Status,
    /// The model Tess asks for, when a server is set up.
    model: Option<String>,
    /// Another server than the one of this computer answers.
    elsewhere: bool,
}

fn read() -> Option<Ai> {
    let status = system::local_model()?;
    let elsewhere = system::other_server(&status.phase).is_some();
    let model = tess_agent::Strata::load_saved()
        .ok()
        .flatten()
        .map(|server| server.model);
    Some(Ai {
        status,
        model,
        elsewhere,
    })
}

#[derive(Default)]
pub(super) struct AiPanel {
    ai: Option<Ai>,
    rx: Option<Receiver<Ai>>,
    simulate: bool,
}

impl AiPanel {
    pub(super) fn start(&mut self, waker: Waker, simulate: bool) {
        self.simulate = simulate;
        if simulate {
            self.ai = Some(Ai {
                status: Status {
                    phase: Phase::Stopped,
                    enabled: false,
                    playing: false,
                },
                model: Some("qwen3.5-4b".into()),
                elsewhere: false,
            });
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            while let Some(ai) = read() {
                if tx.send(ai).is_err() {
                    return;
                }
                waker.wake();
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    pub(super) fn render(&mut self, colors: &ThemeColors, outcome: &mut Outcome) -> Element {
        while let Some(ai) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.ai = Some(ai);
        }
        let mut head = column().gap(4.0).child(title(&tr!("AI"), colors));
        let Some(ai) = &self.ai else {
            return head.child(caption(&tr!("Reading its status…"), colors));
        };
        if let Some(model) = &ai.model {
            head = head.child(caption(model, colors));
        }
        let phase = &ai.status.phase;
        let mut body = column().gap(10.0).child(head);
        body = body.child(note(&says(ai), colors));
        if let Phase::Downloading { done, total } = phase {
            let part = *done as f32 / (*total).max(1) as f32;
            body = body.child(progress_bar(part, Tone::Accent));
        }

        let mut rows = column().gap(1.0);
        let mut add = |id: &str, icon: UiIcon, text: &str| {
            let item = menu_row(
                id,
                Some(glyph(icon, 16.0, colors.text)),
                text,
                colors.text,
                colors,
            );
            let clicked = item.clicked();
            rows = std::mem::take(&mut rows).child(item);
            clicked
        };
        // The password dialog opens below this overlay, so a start closes it.
        let mut start = None;
        if !ai.elsewhere {
            let stopped = *phase == Phase::Stopped;
            if stopped && add("ai-start", UiIcon::Play, &tr!("Start now")) {
                start = Some(StartAi::Now);
            }
            let failed = matches!(phase, Phase::Failed(_));
            if failed && add("ai-retry", UiIcon::Refresh, &tr!("Try again now")) {
                start = Some(StartAi::Again);
            }
            if *phase != Phase::Unset
                && !ai.status.enabled
                && add("ai-always", UiIcon::Power, &tr!("Start with the computer"))
            {
                start = Some(StartAi::Always);
            }
        }
        if (ai.elsewhere || *phase == Phase::Ready)
            && add("ai-open", UiIcon::Sparkles, &tr!("Open Tess"))
        {
            launch("tess-shell toggle tess", self.simulate);
            outcome.close = true;
        }
        let settings = if *phase == Phase::Unset {
            tr!("Choose a model")
        } else {
            tr!("AI settings")
        };
        if add("ai-settings", UiIcon::Settings, &settings) {
            launch("tess-settings --page ai", self.simulate);
            outcome.close = true;
        }
        if let Some(start) = start {
            if !self.simulate {
                start.spawn();
            }
            outcome.close_now = true;
        }
        body.child(div().height(1.0).background(colors.line))
            .child(rows)
    }
}

/// What the AI is doing, for people.
fn says(ai: &Ai) -> String {
    if ai.elsewhere {
        return tr!("Tess uses the server set up in Settings.");
    }
    match &ai.status.phase {
        Phase::Unset => tr!("No model is set up on this computer."),
        Phase::Stopped => tr!("The model isn't running."),
        Phase::Failed(why) => tr!("{why} It tries again each minute.", why = why),
        Phase::Installing => tr!("Installing Strata before its first start."),
        Phase::Downloading { done, total } => {
            let gb = |bytes: u64| format!("{:.1}", bytes as f64 / 1e9);
            tr!(
                "Downloading the model: {done} of {total} GB.",
                done = gb(*done),
                total = gb(*total)
            )
        }
        Phase::Loading => tr!("Loading the model into memory."),
        Phase::Ready => tr!("The model is running."),
        Phase::Paused => tr!("Paused to keep the graphics card free."),
    }
}

//! Messages of the compositor itself, which no program shows: those of `hl.notification` and
//! `hyprctl notify`, and what is wrong with the config.

use std::time::Duration;

use smithay::backend::renderer::gles::GlesTexture;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::Rectangle;

use crate::config::parse_color;
use crate::paint::{Clip, What};
use crate::render::{Canvas, Look, Part};
use crate::state::State;
use crate::text;
use crate::value::Value;

const PADDING: i32 = 12;
const GAP: i32 = 8;

type Made = Option<(f64, Option<(GlesTexture, (i32, i32))>)>;

pub(crate) struct Notice {
    id: i32,
    text: String,
    color: [f32; 4],
    size: f64,
    /// When it goes away, unless it stays.
    until: Option<Duration>,
    picture: Made,
    look: Look,
}

fn icon(value: &Value) -> &'static str {
    match value.text().as_deref() {
        Some("0" | "warning") => "⚠ ",
        Some("1" | "info") => "ℹ ",
        Some("2" | "hint") => "• ",
        Some("3" | "error") => "✖ ",
        Some("4" | "confused") => "? ",
        Some("5" | "ok") => "✔ ",
        _ => "",
    }
}

impl State {
    /// Shows a message, or changes the one with the same number.
    pub(crate) fn notify(&mut self, of: &Value) {
        let id = of.get("id").int().unwrap_or_else(|| {
            self.next_notice -= 1;
            self.next_notice
        });
        let paused = of.get("paused").bool() == Some(true);
        let time = of.get("timeout").num().unwrap_or(5000.).clamp(0., 1e8);
        let now = self.now();
        let long = Duration::from_millis(time as u64);
        let color = parse_color(of.get("color")).filter(|color| color[3] > 0.);
        let notice = Notice {
            id,
            text: format!(
                "{}{}",
                icon(of.get("icon")),
                of.get("text").text().unwrap_or_default()
            ),
            color: color.unwrap_or([0.4, 0.65, 1., 1.]),
            size: of.get("font_size").num().unwrap_or(13.).clamp(4., 100.),
            until: (!paused).then_some(now + long),
            picture: None,
            look: Look::default(),
        };
        match self.notices.iter_mut().find(|other| other.id == id) {
            Some(other) => *other = notice,
            None => self.notices.push(notice),
        }
        let timer = Timer::from_duration(long);
        let _ = self.handle.insert_source(timer, |_, (), state| {
            let now = state.now();
            state
                .notices
                .retain(|notice| notice.until.is_none_or(|until| until > now));
            state.redraw();
            TimeoutAction::Drop
        });
        self.redraw();
    }

    pub(crate) fn is_notified(&self, id: i32) -> bool {
        self.notices.iter().any(|notice| notice.id == id)
    }

    pub(crate) fn dismiss(&mut self, id: Option<i32>) {
        self.notices.retain(|notice| Some(notice.id) != id);
        self.redraw();
    }

    /// Takes the oldest messages away, or all.
    pub(crate) fn dismiss_last(&mut self, count: Option<usize>) {
        let count = count.filter(|count| *count > 0).unwrap_or(usize::MAX);
        self.notices.drain(..count.min(self.notices.len()));
        self.redraw();
    }

    /// The message across the top, or none.
    pub(crate) fn set_error(&mut self, error: Option<(String, [f32; 4])>) {
        self.error = error.map(|(text, color)| Notice {
            id: 0,
            text,
            color,
            size: 11.,
            until: None,
            picture: None,
            look: Look::default(),
        });
        self.redraw();
    }

    /// Messages are on the monitor that has the focus.
    pub(crate) fn notice_parts(&mut self, canvas: &Canvas) -> Vec<Part> {
        let mut parts = Vec::new();
        if self.desk.focused_monitor != canvas.name {
            return parts;
        }
        let whole = canvas.whole();
        let gap = (f64::from(GAP) * canvas.scale) as i32;
        let pad = (f64::from(PADDING) * canvas.scale) as i32;
        let mut y = whole.loc.y + gap;
        let all = self.error.iter_mut().chain(&mut self.notices);
        for notice in all {
            if notice
                .picture
                .as_ref()
                .is_none_or(|(scale, _)| *scale != canvas.scale)
            {
                let look = text::Text {
                    font: text::font("Inter", false, false),
                    size: (notice.size * 4. / 3. * canvas.scale) as f32,
                    color: [1.; 4],
                    most: (whole.size.w - 2 * gap - 4 * pad).max(1) as f32,
                };
                let made = text::line(&mut self.gfx.brush, &notice.text, &look);
                let made =
                    made.and_then(|p| Some((self.gfx.image(&p.pixels, (p.w, p.h))?, (p.w, p.h))));
                notice.picture = Some((canvas.scale, made));
            }
            let Some((_, Some((texture, (w, h))))) = &notice.picture else {
                continue;
            };
            let size = (w + 2 * pad, h + pad);
            let place = Rectangle::new(
                (whole.loc.x + whole.size.w - gap - size.0, y).into(),
                size.into(),
            );
            let words = Rectangle::new((place.loc.x + pad, y + pad / 2).into(), (*w, *h).into());
            let line = Rectangle::new(place.loc, ((4. * canvas.scale) as i32, size.1).into());
            let clip = Clip {
                rect: place,
                radius: (6. * canvas.scale) as f32,
            };
            let gfx = &self.gfx;
            let mut own = [
                gfx.part(&notice.look, 0, 0, words, 1., What::Image(texture.clone())),
                gfx.part(&notice.look, 1, 0, line, 1., What::Fill(notice.color)),
                gfx.part(
                    &notice.look,
                    2,
                    0,
                    place,
                    1.,
                    What::Fill([0.07, 0.07, 0.09, 0.95]),
                ),
            ];
            for part in &mut own {
                part.clip = Some(clip);
            }
            parts.extend(own);
            y += size.1 + gap;
        }
        parts
    }
}

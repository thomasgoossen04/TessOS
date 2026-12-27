//! The widget on the wallpaper: the cover, the song and its controls. It is empty while nothing is
//! open that plays.

use g1::ui::{Align, Cx, Element, Justify, Rect, Shadows, View, column, div, label, row};
use g1::uic::{ThemeColors, Tone, UiIcon, card, current_theme, ornate, progress_bar};
use std::time::Duration;
use tess_music::{Command, Feed, Player, ui};
use tess_ui::Appearance;

pub(crate) const SIZE: (u32, u32) = (380, 132);
const NOWHERE: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 0.0,
    height: 0.0,
};

pub(crate) struct Widget {
    look: Appearance,
    theme_watch: tess_shell::ThemeWatch,
    feed: Option<Feed>,
}

impl Widget {
    pub(crate) fn new(simulate: bool) -> Widget {
        Widget {
            look: Appearance::load(),
            theme_watch: Default::default(),
            feed: simulate.then(Feed::sample),
        }
    }
}

fn controls(feed: &Feed, player: &Player, colors: &ThemeColors) -> Element {
    let mut buttons = row().gap(4.0).align(Align::Center);
    let play = if player.playing() {
        UiIcon::Pause
    } else {
        UiIcon::Play
    };
    for (id, icon, command, there) in [
        (
            "music-previous",
            UiIcon::SkipBack,
            Command::Previous,
            player.can_previous,
        ),
        ("music-play", play, Command::PlayPause, true),
        (
            "music-next",
            UiIcon::SkipForward,
            Command::Next,
            player.can_next,
        ),
    ] {
        if !there {
            continue;
        }
        let main = command == Command::PlayPause;
        let button = ui::control(id, icon, 32.0, colors.text, main, colors);
        if button.clicked() {
            feed.send(player, command);
        }
        buttons = buttons.child(button);
    }
    buttons
}

fn contents(feed: &Feed, player: &Player, height: f32, colors: &ThemeColors) -> Element {
    let line = |text: &str, size: f32| label(text.to_owned()).text_size(size).truncate();
    let radius = current_theme().style.radius.min(12.0);
    let art = (height - 32.0).max(32.0);
    let mut side = column()
        .grow(1.0)
        .shrink(1.0)
        .min_width(0.0)
        .full_height()
        .justify(Justify::Center)
        .gap(3.0)
        .child(
            line(&player.track.title, 15.0)
                .medium()
                .text_color(colors.text),
        )
        .child(line(&player.track.artist, 12.5).text_color(colors.muted))
        .child(div().height(3.0))
        .child(controls(feed, player, colors));
    if let Some(length) = player.track.length {
        let part = player.position().as_secs_f32() / length.as_secs_f32();
        side = side
            .child(div().height(3.0))
            .child(progress_bar(part, Tone::Accent));
    }
    row()
        .full_size()
        .gap(14.0)
        .align(Align::Center)
        .child(ui::cover(feed.picture(), art, art, radius, colors))
        .child(side)
}

impl View for Widget {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.theme_watch.refresh(cx, &mut self.look);
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        let waker = cx.waker();
        let feed = self.feed.get_or_insert_with(|| Feed::start(waker, 320));
        feed.poll(|players| players.first());
        let Some(player) = feed.current() else {
            cx.set_input_region(Some(NOWHERE));
            return div().full_size();
        };
        cx.set_input_region(None);
        if player.playing() && player.track.length.is_some() {
            cx.request_redraw_after(Duration::from_secs(1));
        }
        let height = cx.viewport().height;
        ornate(|| {
            card()
                .full_size()
                .background(self.look.surface_fill())
                .padding(16.0)
                .shadows(Shadows::default())
                .child(contents(feed, player, height, &theme.colors()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{Size, Theme, Ui};

    #[test]
    fn it_shows_what_plays_and_nothing_otherwise() {
        let mut widget = Widget::new(true);
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(SIZE.0 as f32, SIZE.1 as f32);
        for _ in 0..2 {
            ui.frame(&mut widget, size, 1.0, 0.0);
        }
        let button = ui.rect_of("music-next").expect("a button");
        assert!(button.x + button.width <= size.width && button.y + button.height <= size.height);
        widget.feed.as_mut().expect("a feed").players.clear();
        ui.frame(&mut widget, size, 1.0, 0.0);
        assert!(ui.rect_of("music-next").is_none());
    }
}

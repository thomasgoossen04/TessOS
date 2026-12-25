//! A live scene on a monitor's background layer, or the screen saver over all of it. Whoever starts
//! it holds its input: the service writes `pause` and `play` to its
//! input, and the end of that input ends it.

use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use g1::ui::{
    Anchor, AppOptions, Cursor, Cx, Element, Layer, LayerOptions, LinuxOptions, View, Waker,
    WindowOptions,
};
use tess_shell::ThemeWatch;
use tess_ui::Appearance;
use tess_wallpaper::scenes::{self, Scene};

/// Where a scene starts over, before its clock gets too coarse for smooth steps.
const ROUND: f32 = 36_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picture {
    Wallpaper(Scene),
    /// The screen saver of an OLED monitor.
    Saver,
}

struct Live {
    picture: Picture,
    look: Appearance,
    theme: ThemeWatch,
    frame: Duration,
    /// How much faster than the clock it moves.
    speed: f32,
    paused: Arc<AtomicBool>,
    /// How long it has been moving.
    seconds: f32,
    last: Option<Instant>,
    listening: bool,
}

impl Live {
    fn new(picture: Picture, fps: u32, speed: u32) -> Live {
        Live {
            picture,
            look: Appearance::default(),
            theme: ThemeWatch::default(),
            frame: Duration::from_secs(1) / fps.clamp(5, 240),
            speed: speed.clamp(10, 400) as f32 / 100.0,
            paused: Arc::default(),
            // Past the start, where every star and wave is in step.
            seconds: 40.0,
            last: None,
            listening: false,
        }
    }

    /// Moves the scene's clock on, unless it is paused.
    fn step(&mut self, now: Instant) {
        let since = self.last.replace(now).map(|then| now - then);
        if self.paused.load(Ordering::Relaxed) {
            self.last = None;
        } else if let Some(since) = since {
            self.seconds = (self.seconds + since.as_secs_f32().min(0.5) * self.speed) % ROUND;
        }
    }
}

fn listen(paused: Arc<AtomicBool>, waker: Waker) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            paused.store(line == "pause", Ordering::Relaxed);
            waker.wake();
        }
        std::process::exit(0);
    });
}

impl View for Live {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if self.listening {
            self.listening = false;
            listen(Arc::clone(&self.paused), cx.waker());
        }
        self.theme.refresh(cx, &mut self.look);
        self.step(Instant::now());
        if !self.paused.load(Ordering::Relaxed) {
            cx.request_redraw_after(self.frame);
        }
        let colors = self.look.theme().colors();
        match self.picture {
            Picture::Wallpaper(scene) => scene.draw(&colors, self.seconds).full_size(),
            Picture::Saver => scenes::saver(&colors, self.seconds)
                .id("saver")
                .full_size()
                .cursor(Cursor::Hidden),
        }
    }
}

pub(crate) fn show(
    picture: Picture,
    monitor: Option<String>,
    fps: u32,
    speed: u32,
    window: bool,
) -> Result<(), String> {
    let mut live = Live::new(picture, fps, speed);
    live.look = Appearance::load();
    live.listening = !window;
    let (title, name, layer) = match picture {
        Picture::Wallpaper(scene) => (scene.title(), "tess-wallpaper", Layer::Background),
        Picture::Saver => ("Screen saver", "tess-saver", Layer::Overlay),
    };
    let layer = LayerOptions {
        layer,
        anchor: Anchor {
            top: true,
            bottom: true,
            left: true,
            right: true,
        },
        exclusive_zone: -1,
        namespace: name.into(),
        monitor,
        ..Default::default()
    };
    let options = AppOptions {
        window: WindowOptions {
            title: format!("{title} · Wallpaper"),
            size: if window { (1280, 720) } else { (0, 0) },
            linux: LinuxOptions {
                layer: (!window).then_some(layer),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut live, options).map_err(|e| format!("can't show {title}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_scene_goes_on_where_it_stopped() {
        let mut live = Live::new(Picture::Wallpaper(Scene::Waves), 30, 100);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        live.step(at(0));
        live.step(at(100));
        let before = live.seconds;
        assert!((before - 40.1).abs() < 0.001);
        live.paused.store(true, Ordering::Relaxed);
        live.step(at(200));
        live.step(at(90_000));
        assert_eq!(live.seconds, before);
        live.paused.store(false, Ordering::Relaxed);
        live.step(at(90_100));
        assert_eq!(
            live.seconds, before,
            "the first frame only starts the clock"
        );
        live.step(at(90_200));
        assert!((live.seconds - before - 0.1).abs() < 0.001);
    }
}

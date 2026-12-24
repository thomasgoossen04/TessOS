//! The loop: keyboards in, `Ui` frames, pixels out.

mod console;
mod drm;
mod evdev;
mod ffi;
mod keyboard;
mod xkb;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use g1_ui::{InputEvent, Key, KeyPress, Modifiers, Size, SoftwareRenderer, Ui, View, Waker};

pub(crate) use console::restore_console;
use console::{Console, Signals};
use drm::Screen;
use evdev::{Keyboards, Report};
use keyboard::Keyboard;
use xkb::Xkb;

use crate::{BootOptions, Error, Outcome};

/// How often new keyboards and a vanished display are looked for.
const SCAN: Duration = Duration::from_millis(250);
/// The longest sleep, which bounds how late a `Waker` is seen.
const NAP: Duration = Duration::from_millis(50);
/// The shortest time between frames of an animation.
const FRAME: Duration = Duration::from_millis(16);
/// How long to wait at the end for keys to be let go.
const RELEASE: Duration = Duration::from_secs(2);

/// Waits up to `timeout` for a screen, as drivers may still be loading.
fn open_screen(timeout: Duration, signals: &Signals) -> io::Result<Screen> {
    let deadline = Instant::now() + timeout;
    loop {
        match Screen::open() {
            Ok(screen) => return Ok(screen),
            Err(e) if Instant::now() >= deadline || signals.received() => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// The frame state for one screen.
struct Display {
    screen: Screen,
    pixels: Vec<u32>,
    scale: f32,
}

impl Display {
    fn new(screen: Screen, options: &BootOptions) -> Display {
        let automatic = if screen.height >= 1600 { 2.0 } else { 1.0 };
        let pixels = vec![0; screen.width as usize * screen.height as usize];
        Display {
            scale: options.scale.unwrap_or(automatic).max(0.25),
            screen,
            pixels,
        }
    }

    fn frame(
        &mut self,
        ui: &mut Ui,
        view: &mut dyn View,
        renderer: &mut SoftwareRenderer,
        elapsed: Duration,
    ) -> io::Result<()> {
        let size = Size::new(
            self.screen.width as f32 / self.scale,
            self.screen.height as f32 / self.scale,
        );
        let list = ui.frame(view, size, self.scale, elapsed.as_secs_f32());
        renderer.draw(
            list,
            self.screen.width,
            self.screen.height,
            &mut self.pixels,
        );
        self.screen.present(&self.pixels)
    }
}

/// Everything held while the view is shown. Fields drop in order: the screen first, then the
/// keyboards, then the console, which flushes what was typed to it, and the signal handlers.
struct Session {
    /// None only while another screen is being opened.
    display: Option<Display>,
    keyboards: Keyboards,
    _console: Console,
    signals: Signals,
}

impl Drop for Session {
    fn drop(&mut self) {
        // A key still down when its keyboard is let go would repeat into the text prompt.
        let deadline = Instant::now() + RELEASE;
        while self.keyboards.any_key_down() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(crate) fn run(view: &mut dyn View, options: BootOptions) -> Result<Outcome, Error> {
    let xkb = Xkb::new(&options.keymap, &options.compose)?;
    let mut keyboard = Keyboard::new(xkb, options.repeat_delay, options.repeat_interval);
    let signals = Signals::catch();
    let screen = open_screen(options.display_timeout, &signals);
    if signals.received() {
        return Ok(Outcome::Cancelled);
    }
    let screen = screen.map_err(|cause| Error::NoDisplay { cause })?;
    let mut session = Session {
        display: Some(Display::new(screen, &options)),
        keyboards: Keyboards::default(),
        _console: Console::take(),
        signals,
    };
    session.keyboards.scan();

    let mut ui = Ui::new(options.theme);
    let woken = Arc::new(AtomicBool::new(false));
    let flag = woken.clone();
    ui.set_waker(Waker::new(move || flag.store(true, Ordering::Relaxed)));
    let mut renderer = SoftwareRenderer::new();

    let mut events = Vec::new();
    let mut reports = Vec::new();
    let mut modifiers = Modifiers::default();
    let mut lights = (false, false);
    let mut last_frame = Instant::now();
    let mut next_scan = last_frame + SCAN;
    let mut keyboard_since = last_frame;
    // Two frames before any input: the first lays out what focus and zoom then apply to.
    let mut pending: u32 = 2;

    loop {
        if session.signals.received() {
            return Ok(Outcome::Cancelled);
        }
        let now = Instant::now();
        if now >= next_scan {
            next_scan = now + SCAN;
            session.keyboards.scan();
            if session
                .display
                .as_ref()
                .is_some_and(|d| d.screen.check().is_err())
            {
                reopen(&mut session, &options)?;
                pending = 2;
            }
        }
        if !session.keyboards.is_empty() {
            keyboard_since = now;
        } else if options
            .keyboard_timeout
            .is_some_and(|t| now.duration_since(keyboard_since) >= t)
        {
            return Err(Error::NoKeyboard);
        }

        session.keyboards.read(&mut reports);
        keyboard.repeat(now, &mut events);
        let mut reported = reports.drain(..);
        loop {
            let mut submit = false;
            // A frame follows each Enter, so the view acts on it before what was typed next.
            while !submit {
                match reported.next() {
                    Some(Report::Press(code)) => keyboard.press(code, now, &mut events),
                    Some(Report::Release(code)) => keyboard.release(code, &mut events),
                    Some(Report::Lost) => keyboard.release_all(&mut events),
                    None => break,
                }
                submit = events.iter().any(|e| {
                    matches!(
                        e,
                        InputEvent::KeyDown {
                            key: Key::Enter,
                            ..
                        }
                    )
                });
            }
            for event in events.drain(..) {
                match event {
                    InputEvent::KeyDown { key, repeat } => {
                        set(&mut modifiers, key, true);
                        let press = KeyPress {
                            key,
                            modifiers,
                            repeat,
                        };
                        if options.cancel.is_some_and(|s| s.matches(&press)) {
                            return Ok(Outcome::Cancelled);
                        }
                    }
                    InputEvent::KeyUp(key) => set(&mut modifiers, key, false),
                    _ => {}
                }
                ui.push_event(event);
                pending = pending.max(1);
            }
            if !submit {
                break;
            }
            draw(
                &mut session,
                &options,
                &mut ui,
                view,
                &mut renderer,
                &mut last_frame,
            )?;
            pending = 1;
            if ui.close_requested() {
                return Ok(Outcome::Closed);
            }
        }
        drop(reported);

        if keyboard.lights() != lights {
            lights = keyboard.lights();
            session.keyboards.set_lights(lights);
        }

        let now = Instant::now();
        let timer = ui.wake_in().map(|t| last_frame + t);
        let due = pending > 0
            || woken.swap(false, Ordering::Relaxed)
            || timer.is_some_and(|at| now >= at)
            || (ui.needs_frame() && now >= last_frame + FRAME);
        if due {
            pending = pending.saturating_sub(1);
            draw(
                &mut session,
                &options,
                &mut ui,
                view,
                &mut renderer,
                &mut last_frame,
            )?;
            // Nothing outside this program can be asked for or given a clipboard.
            ui.take_clipboard();
            ui.take_paste_request();
            if ui.close_requested() {
                return Ok(Outcome::Closed);
            }
        }

        if pending == 0 {
            let now = Instant::now();
            let animation = ui.needs_frame().then(|| last_frame + FRAME);
            let until = [keyboard.next_repeat(), timer, animation]
                .into_iter()
                .flatten()
                .fold(now + NAP, Instant::min);
            let sleep = until.saturating_duration_since(now);
            ffi::wait(
                &session.keyboards.files(),
                sleep.as_micros().div_ceil(1000) as u64,
            )
            .map_err(|cause| Error::Input { cause })?;
        }
    }
}

fn set(modifiers: &mut Modifiers, key: Key, down: bool) {
    match key {
        Key::Shift => modifiers.shift = down,
        Key::Ctrl => modifiers.ctrl = down,
        Key::Alt => modifiers.alt = down,
        Key::Meta => modifiers.meta = down,
        _ => {}
    }
}

/// Takes whatever screen there is after the one in use went away.
fn reopen(session: &mut Session, options: &BootOptions) -> Result<(), Error> {
    // Let go of the old one first: a card has one master.
    session.display = None;
    let screen = open_screen(options.display_timeout, &session.signals)
        .map_err(|cause| Error::DisplayLost { cause })?;
    session.display = Some(Display::new(screen, options));
    Ok(())
}

fn draw(
    session: &mut Session,
    options: &BootOptions,
    ui: &mut Ui,
    view: &mut dyn View,
    renderer: &mut SoftwareRenderer,
    last_frame: &mut Instant,
) -> Result<(), Error> {
    let now = Instant::now();
    let elapsed = now.duration_since(*last_frame);
    *last_frame = now;
    let shown = session
        .display
        .as_mut()
        .map(|d| d.frame(ui, view, renderer, elapsed));
    if !matches!(shown, Some(Ok(()))) {
        reopen(session, options)?;
        if let Some(display) = &mut session.display {
            display
                .frame(ui, view, renderer, Duration::ZERO)
                .map_err(|cause| Error::DisplayLost { cause })?;
        }
    }
    Ok(())
}

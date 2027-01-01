//! Showcases g1-ui: a small app with tabs, buttons, a text input, toggles, a slider, a scrolling
//! list, an image, a keyboard shortcut and a theme switch. `--bar` shows a layer-shell bar on every monitor instead and
//! `--lock` locks the session until the password `g1` is typed.
//! `--frames N` closes either after N frames.

use std::time::Duration;

use g1::ui::{
    Action, Anchor, AppOptions, Color, Cx, Element, Font, Image, ImageRenderer, Justify,
    LayerOptions, LinuxOptions, LockOptions, Monitor, MonitorEvent, Monitors, Size, TextField,
    Theme, Ui, View, WindowOptions, button, checkbox, column, divider, image, label,
    primary_button, progress, row, scroll_rows, scroll_x, slider, spacer, switch, tabs, text_input,
};

const RESET: Action = Action::new(1);
const TOGGLE_THEME: Action = Action::new(2);
const REMOVE: Action = Action::new(3);

struct App {
    tab: usize,
    dark: bool,
    project: TextField,
    autosave: bool,
    notifications: bool,
    volume: f32,
    items: Vec<String>,
    status: String,
    swatch: Image,
}

impl App {
    fn new() -> App {
        App {
            tab: 0,
            dark: true,
            project: TextField::new("Starfall").with_placeholder("Project name"),
            autosave: true,
            notifications: false,
            volume: 70.0,
            items: (1..=5000).map(|i| format!("Scene {i}")).collect(),
            status: if Font::REGULAR.resolve_glyph('👍').is_some() {
                "Ready 👍".into()
            } else {
                "Ready".into()
            },
            swatch: gradient(96, 64),
        }
    }

    fn general(&mut self, t: &Theme) -> Element {
        let create = primary_button("Create project");
        if create.clicked() {
            self.items.push(self.project.text.clone());
            self.status = format!("Created {}", self.project.text);
        }
        let name = text_input(&mut self.project).width(280.0);
        if name.submitted() {
            self.status = format!("Renamed to {}", self.project.text);
        }
        column().gap(12.0).children([
            label("Project name").text_color(t.text_muted),
            name,
            switch("Autosave every 5 minutes", &mut self.autosave),
            checkbox("Desktop notifications", &mut self.notifications),
            row()
                .gap(10.0)
                .align_center()
                .child(create)
                .child(button("Reset (Ctrl+R)").on_click(RESET)),
        ])
    }

    fn audio(&mut self, t: &Theme) -> Element {
        column().gap(14.0).children([
            row()
                .gap(14.0)
                .align_center()
                .child(label("Master volume").width(120.0))
                .child(slider("volume", &mut self.volume, 0.0..100.0).grow(1.0))
                .child(label(format!("{:.0}%", self.volume)).width(48.0)),
            progress(Some(self.volume / 100.0)),
            label("Indexing samples…").text_color(t.text_muted),
            progress(None),
        ])
    }

    fn scenes(&mut self, t: &Theme) -> Element {
        let list = scroll_rows("scenes", self.items.len(), 36.0, |i| {
            let name = &self.items[i];
            row()
                .padding_xy(10.0, 8.0)
                .rounded(6.0)
                .hover_background(t.control_hover)
                .child(label(name.as_str()).grow(1.0).truncate())
                .child(
                    label("Remove")
                        .text_color(t.danger)
                        .on_click(REMOVE.with_data(i as u64)),
                )
        })
        .height(220.0);
        let moods = scroll_x("moods").height(40.0).gap(6.0).children(
            [
                "Calm", "Tense", "Bright", "Stormy", "Quiet", "Festive", "Eerie",
            ]
            .iter()
            .cycle()
            .take(28)
            .map(|mood| {
                label(*mood)
                    .padding_xy(10.0, 4.0)
                    .rounded(6.0)
                    .background(t.control)
                    .shrink(0.0)
                    .nowrap()
            }),
        );
        row().gap(16.0).children([
            column().grow(1.0).gap(10.0).child(moods).child(list),
            column()
                .gap(8.0)
                .child(image(&self.swatch).rounded(8.0))
                .child(
                    label("A generated image")
                        .text_size(12.0)
                        .text_color(t.text_muted),
                ),
        ])
    }
}

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let t = cx.theme();
        let bar = tabs("sections", &["General", "Audio", "Scenes"], self.tab);
        if let Some(tab) = bar.selected() {
            self.tab = tab;
        }
        let body = match self.tab {
            0 => self.general(&t),
            1 => self.audio(&t),
            _ => self.scenes(&t),
        };
        column()
            .full_size()
            .padding(24.0)
            .gap(16.0)
            .shortcut("Ctrl+R", RESET)
            .children([
                row()
                    .justify(Justify::SpaceBetween)
                    .align_center()
                    .child(label("g1-ui demo").text_size(24.0).medium())
                    .child(
                        button(if self.dark {
                            "Light theme"
                        } else {
                            "Dark theme"
                        })
                        .on_click(TOGGLE_THEME),
                    ),
                bar,
                column()
                    .padding(20.0)
                    .rounded(12.0)
                    .background(t.surface)
                    .border(1.0, t.border)
                    .drop_shadow(4.0, 16.0, Color::BLACK.with_alpha(0.25))
                    .child(body),
                spacer(),
                divider(),
                label(format!("{} · {} scenes", self.status, self.items.len()))
                    .text_size(12.0)
                    .text_color(t.text_muted),
            ])
    }

    fn on_action(&mut self, action: Action, cx: &mut Cx) {
        match action.kind {
            1 => {
                self.volume = 70.0;
                self.status = "Reset".into();
            }
            2 => {
                self.dark = !self.dark;
                cx.set_theme(if self.dark {
                    Theme::dark()
                } else {
                    Theme::light()
                });
            }
            3 => {
                let index = action.data as usize;
                if index < self.items.len() {
                    let removed = self.items.remove(index);
                    self.status = format!("Removed {removed}");
                }
            }
            _ => {}
        }
    }
}

/// A bar across the top of a monitor.
struct Bar {
    monitor: String,
}

impl View for Bar {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let close = button("Close");
        if close.clicked() {
            cx.close();
        }
        row()
            .full_size()
            .padding(4.0)
            .gap(12.0)
            .align_center()
            .child(label(format!("g1-ui bar on {}", self.monitor)).medium())
            .child(spacer())
            .child(close)
    }
}

#[allow(clippy::print_stderr)]
/// Puts a bar on every monitor, also on those plugged in later, until none is left.
fn bars() -> Result<(), g1::ui::Error> {
    let mut monitors = Monitors::open()?;
    let open = |monitor: &Monitor| {
        let name = monitor.name.clone();
        std::thread::spawn(move || {
            let options = AppOptions {
                window: bar_window(name.clone()),
                frame_limit: frame_limit(),
                ..Default::default()
            };
            if let Err(error) = g1::ui::run(&mut Bar { monitor: name }, options) {
                eprintln!("{error}");
            }
        })
    };
    let mut bars: Vec<_> = monitors.list().iter().map(open).collect();
    let mut events = Vec::new();
    while !bars.is_empty() {
        monitors.wait_events(&mut events, Duration::from_millis(200))?;
        for event in events.drain(..) {
            if let MonitorEvent::Added(monitor) = event {
                bars.push(open(&monitor));
            }
        }
        bars.retain(|bar| !bar.is_finished());
    }
    Ok(())
}

/// Two cards with the desktop showing around and between them.
struct Widget {
    blur: bool,
}

impl View for Widget {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = cx.theme();
        let card = |title: &str| {
            column()
                .padding(16.0)
                .gap(10.0)
                .rounded(20.0)
                .background(theme.surface.with_alpha(0.85))
                .child(label(title))
        };
        let close = button("Close");
        if close.clicked() {
            cx.close();
        }
        let blur = switch("Blur behind", &mut self.blur);
        cx.set_blur_behind(self.blur);
        column()
            .padding(12.0)
            .gap(24.0)
            .child(card("Desktop widget").child(blur))
            .child(card("The wallpaper shows through").child(close))
    }
}

fn widget(x11: bool) -> Result<(), g1::ui::Error> {
    g1::ui::run(
        &mut Widget { blur: true },
        AppOptions {
            window: WindowOptions {
                title: "g1-ui widget".into(),
                size: (320, 250),
                transparent: true,
                blur_behind: true,
                linux: LinuxOptions {
                    x11,
                    ..Default::default()
                },
                ..Default::default()
            },
            frame_limit: frame_limit(),
            ..Default::default()
        },
    )
}

fn bar_window(monitor: String) -> WindowOptions {
    let height = 40;
    WindowOptions {
        size: (0, height),
        linux: LinuxOptions {
            layer: Some(LayerOptions {
                anchor: Anchor {
                    top: true,
                    left: true,
                    right: true,
                    ..Default::default()
                },
                exclusive_zone: height as i32,
                namespace: "g1-ui-bar".into(),
                monitor: Some(monitor),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn gradient(width: u32, height: u32) -> Image {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend([(x * 255 / width) as u8, (y * 255 / height) as u8, 200, 255]);
        }
    }
    Image::from_rgba(width, height, pixels)
}

fn frame_limit() -> Option<u64> {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if arg == "--frames" {
            return args.next().and_then(|n| n.parse().ok());
        }
    }
    None
}

/// A lock screen on every monitor.
struct LockScreen {
    password: TextField,
    wrong: bool,
}

impl View for LockScreen {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let password = text_input(&mut self.password);
        cx.focus(self.password.id());
        let entered = password.submitted();
        let unlock = primary_button("Unlock");
        if entered || unlock.clicked() {
            self.wrong = self.password.text != "g1";
            if !self.wrong {
                cx.close();
            }
        }
        let hint = if self.wrong {
            "That isn't it. The password is g1."
        } else {
            "Type g1 to unlock."
        };
        column()
            .full_size()
            .align_center()
            .justify(Justify::Center)
            .gap(12.0)
            .child(label(hint))
            .child(password.width(260.0))
            .child(unlock)
    }
}

/// Draws the demo into a PAM image with transparency, without opening a window.
fn save_image(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(Theme::dark());
    let image =
        ImageRenderer::new()?.render(&mut ui, &mut App::new(), Size::new(760.0, 600.0), 1.0)?;
    let mut bytes = format!(
        "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
        image.width(),
        image.height()
    )
    .into_bytes();
    bytes.extend_from_slice(image.pixels());
    std::fs::write(path, bytes)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--lock") {
        g1::ui::run_lock(
            &mut LockScreen {
                password: TextField::default().with_secret(),
                wrong: false,
            },
            LockOptions::default(),
        )?;
        return Ok(());
    }
    let mut args = std::env::args().skip_while(|arg| arg != "--image").skip(1);
    if let Some(path) = args.next() {
        return save_image(&path);
    }
    if std::env::args().any(|arg| arg == "--widget") {
        widget(std::env::args().any(|arg| arg == "--x11"))?;
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--bar") {
        bars()?;
        return Ok(());
    }
    let mut app = App::new();
    g1::ui::run(
        &mut app,
        AppOptions {
            window: WindowOptions {
                title: "g1-ui demo".into(),
                size: (760, 600),
                ..Default::default()
            },
            frame_limit: frame_limit(),
            ..Default::default()
        },
    )?;
    Ok(())
}

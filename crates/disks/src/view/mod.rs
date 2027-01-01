//! The window: the drives in a sidebar, and the chosen drive or the space it uses beside it.

mod dialogs;
mod drive;
mod space;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{Color, Cx, Element, ElementId, View, Visual, column, div, label, row, scroll_y};
use g1::uic::{
    Size, Toasts, Tone, UiIcon, Variant, app_shell, btn, callout, current_theme, heading, muted,
    ornate, overline, sidebar_item_ui_icon, toast_layer, tr, ui_icon, ui_icon_muted,
};
use tess_disks::size_text;
use tess_ui::Appearance;

use crate::model::{Disk, Medium, Part, Volume};
use crate::ops::{self, Op};
use crate::work::{self, Drives};
use crate::{sample, view::dialogs::Dialog, view::space::Space};

pub(crate) const SIDEBAR: f32 = 250.0;
pub(crate) const CONTENT_MIN: f32 = 600.0;
/// How often the theme is read again.
const THEME_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Drive,
    Space,
}

pub(crate) struct Disks {
    simulate: bool,
    look: Appearance,
    look_at: Instant,
    page: Page,
    /// The drives, `None` until they were read.
    drives: Option<Drives>,
    watch: Option<Receiver<Drives>>,
    /// The object of the chosen drive.
    chosen: String,
    /// The device named on the command line.
    wanted: Option<String>,
    /// Where the chosen part of the drive begins.
    part: Option<u64>,
    dialog: Option<Dialog>,
    running: Option<(String, Receiver<Result<String, String>>)>,
    /// The window closes once nothing is running.
    closing: bool,
    problem: Option<String>,
    space: Space,
    toasts: Toasts,
}

pub(crate) fn drive_icon(medium: Medium) -> UiIcon {
    match medium {
        Medium::Ssd | Medium::HardDisk | Medium::Other => UiIcon::HardDrive,
        Medium::Usb | Medium::Card => UiIcon::Save,
    }
}

/// A bar for how full something is, red when it is nearly full.
fn meter(used: u64, all: u64) -> Element {
    let t = current_theme();
    let share = used as f32 / all.max(1) as f32;
    let color = if share > 0.92 {
        t.palette.danger
    } else {
        t.palette.accent
    };
    row()
        .full_width()
        .height(6.0)
        .rounded(3.0)
        .clip()
        .background(t.palette.field)
        .child(
            div()
                .height(6.0)
                .rounded(3.0)
                .width(g1::ui::Length::Fraction(share.clamp(0.0, 1.0)))
                .background(color),
        )
}

/// A panel in the theme's material.
fn panel() -> Element {
    let t = current_theme();
    column()
        .full_width()
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(t.style.border_width.max(1.0), t.panel_border())
        .rounded(t.style.panel_radius)
}

fn button(id: &str, text: &str, variant: Variant) -> Element {
    btn(text, variant, Size::Sm).id(ElementId::new(id))
}

fn open_folder(path: &Path) -> Result<(), String> {
    let mut child = Command::new("tess-files")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| tr!("can't open the file browser: {error}", error = e))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

impl Disks {
    pub(crate) fn new(
        simulate: bool,
        look: Appearance,
        usage: bool,
        wanted: Option<String>,
    ) -> Disks {
        Disks {
            simulate,
            look,
            look_at: Instant::now(),
            page: if usage { Page::Space } else { Page::Drive },
            drives: simulate.then(|| Ok(sample::disks())),
            watch: None,
            chosen: String::new(),
            wanted,
            part: None,
            dialog: None,
            running: None,
            closing: false,
            problem: None,
            space: Space::default(),
            toasts: Toasts::default(),
        }
    }

    fn disks(&self) -> &[Disk] {
        match &self.drives {
            Some(Ok(disks)) => disks,
            _ => &[],
        }
    }

    fn disk(&self) -> Option<&Disk> {
        self.disks().iter().find(|d| d.object == self.chosen)
    }

    /// The part of the drive that the owner chose.
    fn chosen_part<'a>(&self, disk: &'a Disk) -> Option<&'a Part> {
        let at = self.part?;
        disk.parts.iter().find(|part| part.offset == at)
    }

    fn poll(&mut self, cx: &mut Cx) {
        if !self.simulate {
            let watch = self.watch.get_or_insert_with(|| work::watch(&cx.waker()));
            if let Some(last) = watch.try_iter().last() {
                self.drives = Some(last);
            }
            if self.look_at.elapsed() >= THEME_EVERY {
                self.look = Appearance::load();
                self.look_at = Instant::now();
            }
            cx.request_redraw_after(THEME_EVERY);
        }
        if let Some(wanted) = self.wanted.clone()
            && self.drives.is_some()
        {
            let named = |d: &&Disk| d.device == wanted || d.volumes().any(|v| v.device == wanted);
            if let Some(object) = self.disks().iter().find(named).map(|d| d.object.clone()) {
                self.choose(object);
            }
            self.wanted = None;
        }
        // A drive that was unplugged gives its place to the first one.
        if self.disk().is_none()
            && let Some(first) = self.disks().first().map(|d| d.object.clone())
        {
            self.choose(first);
        }
        // The largest part is the one a drive is about.
        if let Some(disk) = self.disk()
            && self.chosen_part(disk).is_none()
        {
            self.part = disk.parts.iter().max_by_key(|p| p.size).map(|p| p.offset);
        }
        let result = match self.running.as_ref().map(|(_, done)| done.try_recv()) {
            Some(Ok(result)) => Some(result),
            Some(Err(TryRecvError::Disconnected)) => Some(Err(tr!("It stopped halfway."))),
            Some(Err(TryRecvError::Empty)) | None => None,
        };
        if let Some(result) = result {
            self.running = None;
            // It stays to say what went wrong.
            if std::mem::take(&mut self.closing) && result.is_ok() {
                cx.close();
            }
            match result {
                Ok(said) => self.toasts.push(tr!("Done"), said, Tone::Success),
                Err(why) => self.problem = Some(why),
            }
        }
        self.space.poll();
    }

    fn choose(&mut self, object: String) {
        if self.chosen != object {
            self.chosen = object;
            self.part = None;
        }
    }

    /// Starts a change. One runs at a time.
    fn start(&mut self, cx: &mut Cx, op: Op) {
        if self.running.is_some() {
            return;
        }
        self.problem = None;
        let doing = op.doing();
        if self.simulate {
            self.toasts
                .push(tr!("Simulated"), doing.trim_end_matches('…'), Tone::Neutral);
            return;
        }
        self.running = Some((doing, work::spawn(&cx.waker(), move || ops::run(op))));
    }

    fn sidebar(&mut self) -> Element {
        let t = current_theme();
        let mut list = column().gap(4.0).child(
            row()
                .gap(8.0)
                .align_center()
                .padding_xy(6.0, 4.0)
                .child(ui_icon(UiIcon::HardDrive, 20.0))
                .child(heading(&tr!("Disk Manager"), 3).grow(1.0)),
        );
        let space = sidebar_item_ui_icon(
            "nav-space",
            UiIcon::PieChart,
            &tr!("Disk usage"),
            self.page == Page::Space,
            "",
        );
        if space.clicked() {
            self.page = Page::Space;
        }
        list = list
            .child(space)
            .child(div().height(8.0))
            .child(row().padding_xy(10.0, 4.0).child(overline(&tr!("Drives"))));
        let mut picked = None;
        for disk in self.disks() {
            let active = self.page == Page::Drive && disk.object == self.chosen;
            let selected = t
                .palette
                .selection
                .unwrap_or_else(|| t.palette.accent.with_alpha(0.16));
            let mut text = column()
                .grow(1.0)
                .gap(3.0)
                .child(label(&*disk.name).text_size(13.0).medium().truncate())
                .child(muted(&size_text(disk.size)).text_size(11.5));
            if let Some((used, all)) = disk.used() {
                text = text.child(meter(used, all));
            }
            let mut item = row()
                .id(ElementId::new(&format!("drive {}", disk.object)))
                .padding_xy(10.0, 9.0)
                .gap(10.0)
                .align_center()
                .rounded(t.style.radius.min(10.0))
                .background(if active { selected } else { Color::TRANSPARENT })
                .hover(Visual::background(if active {
                    selected
                } else {
                    t.palette.field
                }))
                .focusable()
                .child(ui_icon_muted(drive_icon(disk.medium), 20.0))
                .child(text);
            if disk.health.as_ref().is_some_and(|h| h.failing) {
                item = item.child(g1::uic::ui_icon_styled(
                    UiIcon::Warning,
                    16.0,
                    t.palette.danger,
                ));
            }
            if item.clicked() {
                picked = Some(disk.object.clone());
            }
            list = list.child(item);
        }
        if let Some(object) = picked {
            self.choose(object);
            self.page = Page::Drive;
        }
        column()
            .width(SIDEBAR)
            .full_height()
            .padding(12.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .child(scroll_y("drives").grow(1.0).child(list))
    }

    fn content(&mut self, cx: &mut Cx) -> Element {
        let mut page = column().padding(24.0).gap(18.0).full_width();
        if let Some((doing, _)) = &self.running {
            page = page.child(callout(&tr!("One moment"), doing, Tone::Accent));
            if self.closing {
                let text = tr!("A change to a drive isn't left halfway.");
                let title = tr!("The window closes when this is done");
                page = page.child(callout(&title, &text, Tone::Warning));
            }
        }
        if let Some(problem) = &self.problem {
            page = page.child(callout(&tr!("That didn't work"), problem, Tone::Danger));
        }
        match &self.drives {
            None => page.child(muted(&tr!("Looking for drives…"))),
            Some(Err(why)) => page.child(callout(&tr!("No drives"), why, Tone::Danger)),
            Some(Ok(_)) => match self.page {
                Page::Drive => match self.disk().cloned() {
                    Some(disk) => page.child(self.drive(cx, &disk)),
                    None => page.child(muted(&tr!("This computer has no drives to show."))),
                },
                Page::Space => {
                    let volumes = mounted(self.disks());
                    page.child(self.space.render(cx, self.simulate, &volumes))
                }
            },
        }
    }

    /// Shows what takes up the space where `mount` is.
    fn show_space(&mut self, mount: PathBuf) {
        self.space.choose(mount);
        self.page = Page::Space;
    }
}

/// Every volume whose files can be seen, by name.
fn mounted(disks: &[Disk]) -> Vec<(String, Volume)> {
    disks
        .iter()
        .flat_map(Disk::volumes)
        .filter(|v| v.mounted().is_some())
        .map(|v| (v.name(), v.content().clone()))
        .collect()
}

impl View for Disks {
    /// A change ends with the window, so it waits for that.
    fn on_close(&mut self) -> bool {
        self.closing = self.running.is_some();
        !self.closing
    }

    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        tess_ui::use_theme(cx, self.look.theme());
        cx.set_blur_behind(self.look.see_through());
        let sidebar = ornate(|| self.sidebar());
        let content = ornate(|| self.content(cx));
        let overlay = ornate(|| {
            let dialog = self.dialogs(cx);
            let toasts = (!self.toasts.is_empty()).then(|| toast_layer(&mut self.toasts));
            match (dialog, toasts) {
                (None, None) => None,
                (Some(one), None) | (None, Some(one)) => Some(one),
                (Some(dialog), Some(toasts)) => Some(div().child(dialog).child(toasts)),
            }
        });
        app_shell(Some(sidebar), None, content, None, overlay).background(self.look.window_fill())
    }
}

#[cfg(test)]
mod tests;

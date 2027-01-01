use g1::ui::{InputEvent, MouseButton, Point, Theme, Ui};
use g1::uic::ThemePreset;

use super::*;
use crate::model::Kind;

const WINDOW: g1::ui::Size = g1::ui::Size::new(1080.0, 1100.0);

struct Window {
    ui: Ui,
    app: Disks,
}

impl Window {
    fn new(usage: bool, drive: &str) -> Window {
        let drive = Some(drive.to_owned()).filter(|d| !d.is_empty());
        let mut window = Window {
            ui: Ui::new(Theme::dark()),
            app: Disks::new(true, Appearance::default(), usage, drive),
        };
        window.frames(3);
        window
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.ui.frame(&mut self.app, WINDOW, 1.0, 1.0 / 60.0);
        }
    }

    fn there(&self, id: &str) -> bool {
        self.ui.rect_of(ElementId::new(id)).is_some()
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        struct Probe<'a>(&'a mut Disks, f32);
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let root = self.0.render(cx);
                self.1 = cx.zoom();
                root
            }
        }
        let id = id.into();
        // Dialogs move while they appear.
        self.frames(30);
        let mut probe = Probe(&mut self.app, 1.0);
        self.ui.frame(&mut probe, WINDOW, 1.0, 1.0 / 60.0);
        let zoom = probe.1;
        let r = self.ui.rect_of(id).unwrap_or_else(|| panic!("no {id:?}"));
        let at = Point::new((r.x + r.width / 2.0) * zoom, (r.y + r.height / 2.0) * zoom);
        assert!(at.y < WINDOW.height, "{id:?} is below the window");
        self.ui.push_event(InputEvent::MouseMoved(at));
        self.ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        self.ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        self.frames(3);
    }

    fn part(&self, n: usize) -> String {
        let disk = self.app.disk().expect("a drive");
        format!("part {}", disk.parts[n].offset)
    }
}

#[test]
fn every_part_and_dialog_draws_in_every_theme() {
    for preset in ThemePreset::ALL {
        let mut window = Window::new(false, "");
        window.app.look.preset = preset;
        for disk in sample::disks() {
            window.app.choose(disk.object.clone());
            for part in &disk.parts {
                window.app.part = Some(part.offset);
                window.frames(2);
                let mut dialogs = vec![Dialog::erase(&disk)];
                match &part.kind {
                    Kind::Free => dialogs.push(Dialog::create(&disk, part)),
                    Kind::Volume(volume) => dialogs.extend([
                        Dialog::format(&disk, volume),
                        Dialog::delete(&disk, volume),
                        Dialog::resize(&disk, volume),
                        Dialog::rename(volume),
                        Dialog::passphrase(volume),
                    ]),
                }
                for dialog in dialogs {
                    window.app.dialog = Some(dialog);
                    window.frames(2);
                    assert!(window.there("disks-yes"));
                }
                window.app.dialog = None;
            }
        }
        window.app.page = Page::Space;
        window.frames(3);
        assert!(window.there("item 0"));
    }
}

#[test]
fn the_map_shows_every_part_and_fits() {
    let mut window = Window::new(false, "");
    for disk in sample::disks() {
        window.app.choose(disk.object.clone());
        window.frames(3);
        let mut right = 0.0;
        for part in &disk.parts {
            let id = ElementId::new(&format!("part {}", part.offset));
            let rect = window.ui.rect_of(id).expect("the part");
            assert!(rect.width >= 60.0 && rect.x >= right, "{rect:?}");
            right = rect.x + rect.width;
        }
        assert!(right <= WINDOW.width, "{right}");
        // The largest part is the widest.
        let widths = disk.parts.iter().map(|part| {
            let id = ElementId::new(&format!("part {}", part.offset));
            (part.size, window.ui.rect_of(id).expect("it").width as u32)
        });
        let widest = widths.clone().max_by_key(|(_, width)| *width);
        assert_eq!(widest.map(|w| w.0), widths.map(|w| w.0).max());
    }
}

#[test]
fn what_the_system_runs_from_can_only_grow() {
    let mut window = Window::new(false, "/dev/nvme0n1");
    window.click(window.part(1).as_str());
    for no in ["format", "delete", "unmount", "lock", "check", "at-start"] {
        assert!(!window.there(no), "{no}");
    }
    window.click("erase");
    assert!(window.app.dialog.is_none(), "the drive can't be erased");
    window.click("resize");
    let Some(Dialog::Resize { volume, .. }) = &window.app.dialog else {
        panic!("no dialog");
    };
    assert!(ops::resizable(volume) && !ops::shrinkable(volume));
}

#[test]
fn deleting_needs_a_yes_that_was_meant() {
    let mut window = Window::new(false, "/dev/sda");
    window.click(window.part(0).as_str());
    window.click("delete");
    window.click("disks-yes");
    assert!(window.app.dialog.is_some(), "the box isn't ticked");
    window.ui.push_event(InputEvent::KeyDown {
        key: g1::ui::Key::Enter,
        repeat: false,
    });
    window.frames(2);
    assert!(window.app.toasts.is_empty(), "Enter is no yes");
    if let Some(Dialog::Delete { sure, .. }) = &mut window.app.dialog {
        *sure = true;
    }
    window.click("disks-yes");
    assert!(window.app.dialog.is_none() && !window.app.toasts.is_empty());
}

#[test]
fn a_blank_drive_is_set_up_and_a_locked_volume_opens() {
    let mut window = Window::new(false, "/dev/sdc");
    window.click("create");
    assert!(matches!(window.app.dialog, Some(Dialog::Erase { .. })));
    window.click("disks-no");
    assert!(window.app.dialog.is_none());
    window.click("drive /sample/sdb");
    window.click(window.part(1).as_str());
    assert!(!window.there("mount") && !window.there("resize"));
    window.click("unlock");
    if let Some(Dialog::Unlock(_, passphrase)) = &mut window.app.dialog {
        passphrase.set_text("secret");
    }
    window.click("disks-yes");
    assert!(!window.app.toasts.is_empty());
}

#[test]
fn folders_open_and_the_path_leads_back() {
    let mut window = Window::new(false, "/dev/nvme0n1");
    window.click(window.part(1).as_str());
    window.click("usage");
    assert_eq!(window.app.page, Page::Space);
    window.click("item 0");
    window.click("item 0");
    assert!(window.there("crumb 2"));
    window.click("crumb 0");
    assert!(!window.there("crumb 1"));
    // One that can't be read doesn't open.
    window.click("item 4");
    assert!(!window.there("crumb 10"));
}

#[test]
fn the_longest_dialog_keeps_its_buttons_in_the_smallest_window() {
    let mut window = Window::new(false, "/dev/sda");
    let disk = window.app.disk().cloned().expect("a drive");
    let mut dialog = Dialog::erase(&disk);
    dialog.encrypt();
    window.app.dialog = Some(dialog);
    let small = g1::ui::Size::new(SIDEBAR + CONTENT_MIN, 520.0);
    for _ in 0..40 {
        window.ui.frame(&mut window.app, small, 1.0, 1.0 / 60.0);
    }
    let yes = window.ui.rect_of(ElementId::new("disks-yes")).expect("it");
    assert!(yes.y + yes.height <= small.height, "{yes:?}");
}

#[test]
fn closing_waits_for_a_change_and_stays_when_it_failed() {
    let mut window = Window::new(false, "");
    assert!(window.app.on_close());
    let change = |window: &mut Window, result: Result<String, String>| {
        let (send, done) = std::sync::mpsc::channel();
        window.app.running = Some(("Resizing".into(), done));
        assert!(!window.app.on_close());
        window.frames(1);
        assert!(!window.ui.close_requested());
        send.send(result).expect("open");
        window.frames(1);
    };
    change(&mut window, Err("It is in use.".into()));
    assert!(!window.ui.close_requested() && window.app.problem.is_some());
    change(&mut window, Ok("Done".into()));
    assert!(window.ui.close_requested());
}

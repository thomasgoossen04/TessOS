//! The wizard driven without a window, on a simulated machine.

use std::time::Duration;

use g1::ui::{DrawCommand, DrawList, Size, Theme, Ui};
use g1::uic::ThemePreset;

use super::*;

fn wizard(fail: bool) -> Wizard {
    let mut machine = Machine::simulated(fail);
    if let Machine::Simulated(sim) = &mut machine {
        sim.pace = Duration::ZERO;
    }
    Wizard::new(machine)
}

fn frame(ui: &mut Ui, wizard: &mut Wizard) -> DrawList {
    ui.frame(wizard, Size::new(1100.0, 760.0), 1.0, 1.0 / 60.0)
        .clone()
}

fn wait(ui: &mut Ui, wizard: &mut Wizard, done: impl Fn(&Wizard) -> bool) {
    for _ in 0..1000 {
        frame(ui, wizard);
        if done(wizard) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("still on {:?}", wizard.page);
}

/// Walks from the welcome page to the review, choosing what each page needs.
fn fill_in(ui: &mut Ui, w: &mut Wizard) {
    for expected in [
        Page::Appearance,
        Page::Keyboard,
        Page::Region,
        Page::Network,
    ] {
        w.next();
        assert_eq!(w.page, expected);
        frame(ui, w);
    }
    w.next();
    assert_eq!(w.page, Page::Network, "offline must not continue");
    wait(ui, w, |w| w.scanned);
    w.network = Some("Tessellate".into());
    w.network_password.set_text("wrong");
    w.join();
    wait(ui, w, |w| w.network_job.is_none());
    assert!(!w.online && !w.network_error.is_empty());
    w.network_password.set_text("correct horse");
    w.join();
    wait(ui, w, |w| w.online);
    w.next();
    frame(ui, w);
    w.disk = Some("/dev/sdb".into());
    assert!(w.problem().is_some(), "a disk in use can't be chosen");
    w.disk = Some("/dev/nvme0n1".into());
    w.passphrase.set_text("disk secret");
    w.passphrase_again.set_text("disk secre");
    w.next();
    assert_eq!(w.page, Page::Disk);
    w.passphrase_again.set_text("disk secret");
    w.next();
    w.user.set_text("alex");
    w.password.set_text("user secret");
    w.password_again.set_text("user secret");
    for expected in [Page::Drivers, Page::Ai, Page::Review] {
        w.next();
        assert_eq!(w.page, expected);
        frame(ui, w);
    }
}

#[test]
fn installs_after_every_choice() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    frame(&mut ui, &mut w);
    fill_in(&mut ui, &mut w);
    assert_eq!(w.config().check(), Ok(()));
    w.confirming = true;
    frame(&mut ui, &mut w);
    w.start_install();
    wait(&mut ui, &mut w, |w| w.page == Page::Done);
    assert_eq!(w.install.percent, 97);
    assert!(w.install.log.iter().any(|l| l.contains("pacstrap")));
}

#[test]
fn a_failure_leads_back_to_the_review_with_the_choices_kept() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(true));
    fill_in(&mut ui, &mut w);
    w.start_install();
    wait(&mut ui, &mut w, |w| w.page == Page::Failed);
    assert!(w.install.error.contains("pacstrap"));
    w.back();
    assert_eq!(w.page, Page::Review);
    w.back();
    w.back();
    assert_eq!(w.page, Page::Drivers);
    assert_eq!(w.user.text, "alex");
    assert_eq!(w.disk.as_deref(), Some("/dev/nvme0n1"));
}

#[test]
fn the_passphrase_page_types_in_the_us_layout() {
    let mut w = wizard(false);
    w.keyboard = 11;
    w.page = Page::Disk;
    assert_eq!(w.typing_keyboard(), 0);
    w.page = Page::Account;
    assert_eq!(w.typing_keyboard(), 11);
}

#[test]
fn every_theme_draws_every_page_and_reaches_the_config() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    for preset in ThemePreset::ALL {
        w.appearance.preset = preset;
        for page in STEPS {
            w.page = page;
            assert!(!frame(&mut ui, &mut w).commands.is_empty(), "{page:?}");
        }
        assert_eq!(w.config().appearance.preset, preset);
    }
}

#[test]
fn the_panel_fits_the_window_and_long_choices_do_not_scroll() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    for preset in ThemePreset::ALL {
        w.appearance.preset = preset;
        for page in STEPS {
            w.page = page;
            frame(&mut ui, &mut w);
            frame(&mut ui, &mut w);
            let rect = |id: &str| ui.rect_of(id).expect("drawn");
            let (root, footer) = (rect("root"), rect("footer"));
            assert!(
                footer.y + footer.height <= root.height && footer.x + footer.width <= root.width,
                "{preset:?} {page:?} {footer:?} in {root:?}"
            );
            if matches!(page, Page::Appearance | Page::Keyboard | Page::Region) {
                let (view, content) = (rect("page"), rect("content"));
                assert!(
                    content.height <= view.height && content.width <= view.width,
                    "{preset:?} {content:?} in {view:?}"
                );
            }
        }
    }
}

#[test]
fn passwords_are_not_drawn() {
    let hidden = |w: &mut Wizard| {
        let mut ui = Ui::new(Theme::dark());
        frame(&mut ui, w)
            .commands
            .iter()
            .filter(|c| matches!(c, DrawCommand::Glyph { color, .. } if color.a == 0.0))
            .count()
    };
    let mut w = wizard(false);
    w.page = Page::Account;
    w.password.set_text("abcdef");
    w.password_again.set_text("abc");
    assert_eq!(hidden(&mut w), 9);
    w.show_secrets = true;
    assert_eq!(hidden(&mut w), 0);
}

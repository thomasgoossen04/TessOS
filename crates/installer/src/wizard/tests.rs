//! The wizard driven without a window, on a simulated machine.

use std::time::Duration;

use g1::ui::{DrawCommand, DrawList, InputEvent, Key, MouseButton, Point, Size, Theme, Ui};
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

/// Walks from the keyboard page to the review, choosing what each page needs.
fn fill_in(ui: &mut Ui, w: &mut Wizard) {
    for expected in [Page::Appearance, Page::Region] {
        w.next();
        assert_eq!(w.page, expected);
        frame(ui, w);
    }
    w.next();
    assert_eq!(w.page, Page::Region, "a time zone has to be chosen");
    w.timezone = Some("Europe/Brussels".into());
    w.next();
    assert_eq!(w.page, Page::Network);
    frame(ui, w);
    w.next();
    assert_eq!(w.page, Page::Disk, "installation works offline");
    w.back();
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
    w.next();
    assert_eq!(w.page, Page::Loader);
    frame(ui, w);
    w.next();
    assert_eq!(w.page, Page::Encryption);
    w.passphrase.set_text("disk secret");
    w.passphrase_again.set_text("disk secre");
    w.next();
    assert_eq!(w.page, Page::Encryption);
    w.passphrase_again.set_text("disk secret");
    w.next();
    w.user.set_text("alex");
    w.password.set_text("user secret");
    w.password_again.set_text("user secret");
    for expected in [Page::Drivers, Page::Updates, Page::Review] {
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
    // Only the last lines are kept.
    assert!(w.install.log.iter().any(|l| l.contains("umount -R /mnt")));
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
    assert_eq!(w.page, Page::Updates);
    assert_eq!(w.user.text, "alex");
    assert_eq!(w.disk.as_deref(), Some("/dev/nvme0n1"));
}

#[test]
fn no_time_zone_is_chosen_for_the_owner_and_utc_can_be() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    w.page = Page::Region;
    frame(&mut ui, &mut w);
    assert_eq!(w.problem().as_deref(), Some("Choose a time zone."));
    let utc = ui.rect_of("UTC").expect("listed first");
    // The wizard is drawn at 1.1 times the size.
    let point = Point::new(
        (utc.x + utc.width * 0.5) * 1.1,
        (utc.y + utc.height * 0.5) * 1.1,
    );
    ui.push_event(InputEvent::MouseMoved(point));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    frame(&mut ui, &mut w);
    frame(&mut ui, &mut w);
    assert_eq!(w.timezone.as_deref(), Some("UTC"));
    assert_eq!(w.problem(), None);
}

#[test]
fn only_full_encryption_switches_to_us() {
    let mut w = wizard(false);
    w.keyboard = 11;
    assert_eq!(w.page, Page::Keyboard);
    w.page = Page::Encryption;
    assert_eq!(w.typing_keyboard(), 11);
    w.set_encryption(Encryption::Full);
    assert_eq!(w.typing_keyboard(), 0);
    w.page = Page::Account;
    assert_eq!(w.typing_keyboard(), 11);
}

#[test]
fn windows_is_only_erased_when_told() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    w.enter(Page::Disk);
    w.set_disk("/dev/sdc");
    frame(&mut ui, &mut w);
    assert!(w.problem().is_some(), "Windows is on it");
    w.erase_windows = true;
    assert_eq!(w.problem(), None);

    w.set_disk("/dev/nvme1n1");
    frame(&mut ui, &mut w);
    assert!(!w.erase_windows, "it was meant for the other disk");
    assert_eq!(w.problem(), None);
    assert!(w.config().esp.is_some_and(|esp| esp.others == [2, 3]));
    w.erase_windows = true;
    assert_eq!(w.config().esp, None);
}

#[test]
fn signed_boot_offers_the_tpm_and_no_full_encryption() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    w.set_encryption(Encryption::Full);
    w.set_loader(Loader::Signed);
    assert_eq!(w.encryption, Encryption::Partial);
    for page in STEPS {
        w.page = page;
        frame(&mut ui, &mut w);
    }
    assert!(w.config().tpm);
    w.set_encryption(Encryption::None);
    assert!(!w.config().tpm);
    w.set_encryption(Encryption::Partial);
    w.set_loader(Loader::Grub);
    assert!(!w.config().tpm);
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
            for _ in 0..3 {
                frame(&mut ui, &mut w);
            }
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
                    "{preset:?} {page:?} {content:?} in {view:?}"
                );
            }
        }
    }
}

fn glyphs(list: &DrawList) -> Vec<u16> {
    list.commands
        .iter()
        .filter_map(|c| match c {
            DrawCommand::Glyph { glyph, color, .. } if color.a > 0.0 => Some(*glyph),
            _ => None,
        })
        .collect()
}

/// Shows the Wi-Fi password field and clicks into it.
fn click_password(w: &mut Wizard) -> Ui {
    let mut ui = Ui::new(Theme::dark());
    w.page = Page::Network;
    w.scanned = true;
    w.networks = w.machine.scan().expect("simulated networks");
    w.network = Some("Tessellate".into());
    for _ in 0..3 {
        frame(&mut ui, w);
    }
    let rect = ui.rect_of(w.network_password.id()).expect("drawn");
    let zoomed = |v: f32| v * 1.1;
    let at = Point::new(zoomed(rect.x + 20.0), zoomed(rect.y + rect.height / 2.0));
    for event in [
        InputEvent::MouseMoved(at),
        InputEvent::MouseDown(MouseButton::Left),
        InputEvent::MouseUp(MouseButton::Left),
    ] {
        ui.push_event(event);
    }
    frame(&mut ui, w);
    frame(&mut ui, w);
    ui
}

/// Sends one input and returns the cursor's place in the password afterwards.
fn send(ui: &mut Ui, w: &mut Wizard, event: InputEvent) -> usize {
    ui.push_event(event);
    frame(ui, w);
    frame(ui, w);
    w.network_password.cursor()
}

fn key(key: Key) -> InputEvent {
    InputEvent::KeyDown { key, repeat: false }
}

#[test]
fn typing_key_by_key_keeps_the_order_and_moves_the_cursor() {
    let mut w = wizard(false);
    let mut ui = click_password(&mut w);
    let at: Vec<usize> = ["a", "é", "c"]
        .into_iter()
        .map(|c| send(&mut ui, &mut w, InputEvent::Text(c.into())))
        .collect();
    assert_eq!(w.network_password.text, "aéc");
    assert_eq!(at, [1, 3, 4]);
    let left = send(&mut ui, &mut w, key(Key::Left));
    assert_eq!(left, 3);
    send(&mut ui, &mut w, InputEvent::Text("x".into()));
    send(&mut ui, &mut w, key(Key::Backspace));
    send(&mut ui, &mut w, key(Key::Backspace));
    assert_eq!(w.network_password.text, "ac");
}

#[test]
fn a_typed_password_is_never_drawn_as_itself() {
    let typed = |text: &str, shown: bool| {
        let mut w = wizard(false);
        w.show_secrets = shown;
        let mut ui = click_password(&mut w);
        ui.push_event(InputEvent::Text(text.into()));
        [(); 2].map(|()| glyphs(&frame(&mut ui, &mut w)))
    };
    assert_eq!(typed("abcdefgh", false), typed("stuvwxyz", false));
    assert_ne!(typed("abcdefgh", true), typed("stuvwxyz", true));
}

#[test]
fn a_password_shown_and_hidden_again_is_masked() {
    let hidden = |text: &str| {
        let mut w = wizard(false);
        let mut ui = click_password(&mut w);
        ui.push_event(InputEvent::Text(text.into()));
        frame(&mut ui, &mut w);
        for shown in [true, false] {
            w.show_secrets = shown;
            frame(&mut ui, &mut w);
        }
        glyphs(&frame(&mut ui, &mut w))
    };
    assert_eq!(hidden("abcdefgh"), hidden("stuvwxyz"));
}

#[test]
fn a_page_sits_in_the_middle_of_its_room() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    w.page = Page::Account;
    for _ in 0..4 {
        frame(&mut ui, &mut w);
    }
    let (view, content) = (ui.rect_of("page"), ui.rect_of("content"));
    let (view, content) = view.zip(content).expect("drawn");
    let above = content.y - view.y;
    let below = view.y + view.height - content.y - content.height;
    assert!(
        above > 10.0 && (above - below).abs() < 2.0,
        "{above} {below}"
    );
}

#[test]
fn an_untouched_page_stops_drawing() {
    for page in [Page::Keyboard, Page::Appearance, Page::Account] {
        let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
        w.page = page;
        for _ in 0..120 {
            frame(&mut ui, &mut w);
        }
        assert!(!ui.needs_frame(), "{page:?}");
    }
}

#[test]
fn the_panel_sits_in_the_middle_of_any_window() {
    for (width, height) in [
        (900.0, 620.0),
        (1100.0, 760.0),
        (1280.0, 800.0),
        (2560.0, 1440.0),
    ] {
        let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
        for _ in 0..4 {
            ui.frame(&mut w, Size::new(width, height), 1.0, 1.0 / 60.0);
        }
        let (root, panel) = ui.rect_of("root").zip(ui.rect_of("panel")).expect("drawn");
        let left = panel.x - root.x;
        let right = root.width - panel.width - left;
        let above = panel.y - root.y;
        let below = root.height - panel.height - above;
        assert!(
            (left - right).abs() < 2.0 && (above - below).abs() < 2.0,
            "{width}x{height}: {left} {right} {above} {below}"
        );
    }
}

#[test]
fn the_menu_opens_a_terminal_and_closes() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    let click = |ui: &mut Ui, w: &mut Wizard, id: &str| {
        for _ in 0..3 {
            frame(ui, w);
        }
        let r = ui.rect_of(id).expect("drawn");
        println!("{id}: {r:?}");
        let at = Point::new((r.x + r.width / 2.0) * 1.1, (r.y + r.height / 2.0) * 1.1);
        for event in [
            InputEvent::MouseMoved(at),
            InputEvent::MouseDown(MouseButton::Left),
            InputEvent::MouseUp(MouseButton::Left),
        ] {
            ui.push_event(event);
        }
        frame(ui, w);
    };
    click(&mut ui, &mut w, "menu-button");
    assert!(w.menu_open);
    click(&mut ui, &mut w, "menu-terminal");
    assert!(!w.menu_open && w.notice.contains("terminal"));
    click(&mut ui, &mut w, "menu-button");
    ui.push_event(key(Key::Escape));
    frame(&mut ui, &mut w);
    assert!(!w.menu_open);
}

#[test]
fn one_password_asks_for_no_other() {
    let mut w = wizard(false);
    w.page = Page::Account;
    w.user.set_text("alex");
    w.passphrase.set_text("disk secret");
    assert!(w.problem().is_some());
    w.one_password = true;
    assert_eq!(w.problem(), None);
    let config = w.config();
    assert!(config.autologin && config.password == "disk secret");
    assert!(config.ai.is_none() && config.local.is_none());
}

#[test]
fn disabling_encryption_drops_disk_secrets_and_requires_a_login() {
    let mut w = wizard(false);
    w.page = Page::Encryption;
    w.passphrase.set_text("disk secret");
    w.passphrase_again.set_text("disk secret");
    w.one_password = true;
    w.set_encryption(Encryption::None);
    assert!(w.passphrase.text.is_empty() && w.passphrase_again.text.is_empty());
    assert!(!w.one_password);
    w.next();
    assert_eq!(w.page, Page::Account);
    w.user.set_text("alex");
    w.disk = Some("/dev/vda".into());
    assert!(w.problem().is_some());
    w.password.set_text("login");
    w.password_again.set_text("login");
    assert_eq!(w.problem(), None);
    w.timezone = Some("UTC".into());
    let mut config = w.config();
    assert_eq!(config.check(), Ok(()));
    config.autologin = true;
    assert!(config.check().is_err());
    w.back();
    w.set_encryption(Encryption::Partial);
    assert!(w.problem().is_some());
    w.passphrase.set_text("café");
    w.passphrase_again.set_text("café");
    assert!(w.problem().is_some());
}

#[test]
fn the_heading_sits_beside_the_icon_and_the_page_has_equal_margins() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    for size in [Size::new(900., 620.), Size::new(1280., 800.)] {
        for preset in ThemePreset::ALL {
            w.appearance.preset = preset;
            for page in STEPS
                .into_iter()
                .chain([Page::Installing, Page::Done, Page::Failed])
            {
                w.page = page;
                for _ in 0..3 {
                    ui.frame(&mut w, size, 1., 1. / 60.);
                }
                let rect = |name: &str| ui.rect_of(name).expect("drawn");
                let (icon, title, text) = (
                    rect("page-icon"),
                    rect("page-title"),
                    rect("page-description"),
                );
                assert!(
                    title.x > icon.x + icon.width
                        && title.x + title.width <= text.x + text.width + 0.1,
                    "{preset:?} {page:?} {title:?} {text:?}"
                );
                assert!((icon.y + icon.height / 2. - title.y - title.height / 2.).abs() < 1.);
                assert_eq!(text.x, icon.x);
                assert!(text.y > (icon.y + icon.height).max(title.y + title.height));
                let (panel, content) = (rect("panel"), rect("page-body"));
                let left = icon.x - panel.x;
                let right = panel.x + panel.width - content.x - content.width;
                assert!(
                    (left - right).abs() < 1.,
                    "{preset:?} {page:?} {left} {right}"
                );
                let (header, footer) = (rect("header"), rect("footer"));
                for (edge, row) in [(header.x, "header"), (footer.x, "footer")] {
                    assert!((edge - icon.x).abs() < 0.1, "{preset:?} {page:?} {row}");
                }
            }
        }
    }
}

#[test]
fn time_zones_are_found_by_city_and_country() {
    let table = "# codes\tcoordinates\tTZ\tcomments\n\
                 US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n\
                 NL\t+5222+00454\tEurope/Amsterdam\n\
                 BE\t+5050+00420\tEurope/Brussels\n";
    let countries = "# code\tname\nBE\tBelgium\nNL\tNetherlands\nUS\tUnited States\n";
    let zones = super::zones(table, countries);
    let found = |search: &str| -> Vec<&str> {
        let found = zones.iter().filter(|zone| zone.matches(search));
        found.map(|zone| zone.name.as_str()).collect()
    };
    let all = [
        "UTC",
        "America/New_York",
        "Europe/Amsterdam",
        "Europe/Brussels",
    ];
    assert_eq!(found(""), all);
    assert_eq!(found("netherl"), ["Europe/Amsterdam"]);
    assert_eq!(found("amsterdam "), ["Europe/Amsterdam"]);
    assert_eq!(found("New York"), ["America/New_York"]);
    assert_eq!(found("new_york"), ["America/New_York"]);
    assert_eq!(found("united states"), ["America/New_York"]);
    assert!(found("atlantis").is_empty());
}

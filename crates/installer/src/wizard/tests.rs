//! The wizard driven without a window, on a simulated machine.

use std::time::Duration;

use g1::ui::{DrawCommand, DrawList, InputEvent, Key, MouseButton, Point, Size, Theme, Ui};
use g1::uic::ThemePreset;

use super::*;
use g1::ui::ElementId;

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
    assert_eq!(w.page, Page::Disk, "installation works offline");
    w.back();
    wait(ui, w, |w| w.scanned);
    w.network = Some("Tessellate".into());
    w.network_password.set("wrong");
    w.join();
    wait(ui, w, |w| w.network_job.is_none());
    assert!(!w.online && !w.network_error.is_empty());
    w.network_password.set("correct horse");
    w.join();
    wait(ui, w, |w| w.online);
    w.next();
    frame(ui, w);
    w.disk = Some("/dev/sdb".into());
    assert!(w.problem().is_some(), "a disk in use can't be chosen");
    w.disk = Some("/dev/nvme0n1".into());
    w.passphrase.set("disk secret");
    w.passphrase_again.set("disk secre");
    w.next();
    assert_eq!(w.page, Page::Disk);
    w.passphrase_again.set("disk secret");
    w.next();
    w.user.set_text("alex");
    w.password.set("user secret");
    w.password_again.set("user secret");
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
    let rect = ui.rect_of(w.network_password.field().id()).expect("drawn");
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

/// Sends one input and returns where the cursor is drawn afterwards.
fn send(ui: &mut Ui, w: &mut Wizard, event: InputEvent) -> f32 {
    ui.push_event(event);
    frame(ui, w);
    frame(ui, w);
    let caret = w.network_password.field().id().child(9);
    ui.rect_of(caret).expect("a cursor").x
}

fn key(key: Key) -> InputEvent {
    InputEvent::KeyDown { key, repeat: false }
}

#[test]
fn typing_key_by_key_keeps_the_order_and_moves_the_cursor() {
    let mut w = wizard(false);
    let mut ui = click_password(&mut w);
    let at: Vec<f32> = ["a", "é", "c"]
        .into_iter()
        .map(|c| send(&mut ui, &mut w, InputEvent::Text(c.into())))
        .collect();
    assert_eq!(w.network_password.value(), "aéc");
    assert!(at[1] - at[0] > 9.0 && at[2] - at[1] > 9.0, "{at:?}");
    let left = send(&mut ui, &mut w, key(Key::Left));
    assert!(at[2] - left > 9.0, "{left} {at:?}");
    send(&mut ui, &mut w, InputEvent::Text("x".into()));
    send(&mut ui, &mut w, key(Key::Backspace));
    send(&mut ui, &mut w, key(Key::Backspace));
    assert_eq!(w.network_password.value(), "ac");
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
    for page in [Page::Welcome, Page::Appearance, Page::Account] {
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
    w.passphrase.set("disk secret");
    assert!(w.problem().is_some());
    w.one_password = true;
    assert_eq!(w.problem(), None);
    let config = w.config();
    assert!(config.autologin && config.password == "disk secret");
}

#[test]
fn strata_requires_an_answer_for_the_exact_server_and_model() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    w.enter(Page::Ai);
    assert!(w.config().ai.is_none());
    w.ai = STRATA;
    for invalid in ["", "http://host:8080/v1", "127.0.0.1:0", "0.0.0.0:8080"] {
        w.endpoint.set_text(invalid);
        assert!(w.strata().is_err());
    }
    w.endpoint.set_text("10.0.2.2:8080");
    assert!(w.strata().is_err());
    w.model.set_text("Qwen4");
    w.next();
    assert_eq!(w.page, Page::Ai);
    w.test_strata();
    w.model.set_text("Other");
    wait(&mut ui, &mut w, |w| w.probe.is_none());
    assert!(w.problem().is_some());
    w.model.set_text("Qwen4");
    w.endpoint.set_text("10.0.2.2:9090");
    assert!(w.problem().is_some());
    w.endpoint.set_text("10.0.2.2:8080");
    w.next();
    assert_eq!(w.page, Page::Review);
    assert_eq!(
        w.config().ai.expect("settings").file(),
        "provider=strata\nserver=10.0.2.2:8080\nmodel=Qwen4\n"
    );
    w.back();
    assert_eq!(w.model.text, "Qwen4");
    w.ai = AI_CHOICES.len() - 1;
    assert!(w.config().ai.is_none());
}

#[test]
fn failed_strata_test_allows_retry_or_skip() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(true));
    w.enter(Page::Ai);
    w.ai = STRATA;
    w.endpoint.set_text("10.0.2.2:8080");
    w.model.set_text("Qwen4");
    w.test_strata();
    wait(&mut ui, &mut w, |w| w.probe.is_none());
    assert_eq!(w.problem(), Some("The simulated server did not answer."));
    w.test_strata();
    assert!(w.probe.is_some());
    w.ai = AI_CHOICES.len() - 1;
    w.next();
    assert_eq!(w.page, Page::Review);
    assert!(w.config().ai.is_none());
}

#[test]
fn a_local_model_is_offered_at_once_and_must_fit() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    w.disks = w.machine.disks().expect("disks");
    w.disk = Some("/dev/nvme0n1".into());
    w.enter(Page::Ai);
    w.ai = LOCAL;
    frame(&mut ui, &mut w);
    assert_eq!(w.problem(), None, "a small model needs no list");
    assert_eq!(w.config().local.expect("choice").model, "Qwen3.5-4B");
    wait(&mut ui, &mut w, |w| w.catalog.is_some());
    let at = |w: &Wizard, name: &str| w.models.iter().position(|m| m.model == name);
    assert!(!w.fits(&w.models[at(&w, "Q8_0").expect("big")], 32.0));
    assert!(w.fits(&w.models[at(&w, "IQ2_XS").expect("swift")], 32.0));
    w.picked = at(&w, "IQ2_XS");
    assert_eq!(w.problem(), None);
    let config = w.config();
    assert_eq!(config.local.expect("choice").model, "IQ2_XS");
    let ai = config.ai.expect("settings");
    assert_eq!(ai.server.to_string(), "127.0.0.1:8080");
    assert_eq!(ai.model, "swift-iq2_xs");
    w.picked = at(&w, "Q8_0");
    assert!(w.problem().is_some(), "4 TB does not fit");
    w.ai = AI_CHOICES.len() - 1;
    assert!(w.config().local.is_none() && w.config().ai.is_none());
}

#[test]
fn an_unreadable_model_list_leaves_the_other_choices() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(true));
    w.disks = w.machine.disks().expect("disks");
    w.disk = Some("/dev/nvme0n1".into());
    w.enter(Page::Ai);
    w.ai = LOCAL;
    frame(&mut ui, &mut w);
    wait(&mut ui, &mut w, |w| w.catalog.is_some());
    assert_eq!(w.problem(), None, "the small models are still offered");
    w.ai = AI_CHOICES.len() - 1;
    assert_eq!(w.problem(), None);
}

#[test]
fn the_model_list_is_searched_and_leaves_out_what_does_not_fit() {
    let (mut ui, mut w) = (Ui::new(Theme::dark()), wizard(false));
    w.disks = w.machine.disks().expect("disks");
    w.disk = Some("/dev/nvme0n1".into());
    w.enter(Page::Ai);
    w.ai = LOCAL;
    frame(&mut ui, &mut w);
    wait(&mut ui, &mut w, |w| w.catalog.is_some());
    let shown = |ui: &mut Ui, w: &mut Wizard, key: &str| {
        frame(ui, w);
        frame(ui, w);
        ui.rect_of(ElementId::new(key)).is_some()
    };
    let big = "model unsloth Q8_0";
    let small = "model llama Qwen3.5-2B";
    assert!(shown(&mut ui, &mut w, small));
    assert!(!shown(&mut ui, &mut w, big));
    w.only_fitting = false;
    assert!(shown(&mut ui, &mut w, big));
    w.model_search.set_text("qwen 3.8");
    assert!(shown(&mut ui, &mut w, big));
    assert!(!shown(&mut ui, &mut w, small));
}

//! Tests of the protocols for screenshots, taskbars, display settings and remote desktops.

use super::tests::PLAIN;
use super::*;

const LEFT: i32 = 0x110;

/// The arguments of a request that are all numbers.
fn ints<const N: usize>(all: [i32; N]) -> Vec<Arg<'static>> {
    all.into_iter().map(Int).collect()
}

fn fixed(value: f64) -> i32 {
    (value * 256.) as i32
}

#[track_caller]
fn is(memory: &std::fs::File, w: i32, at: (i32, i32), color: u32) {
    let found = color_at(memory, w, at.0, at.1);
    assert!(
        alike(found, color),
        "{found:06x} at {at:?} instead of {color:06x}"
    );
}

#[test]
fn a_screenshot_shows_the_screen_and_the_next_one_waits_for_news() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let window = desktop.window(&mut program, "red", 0xffff_0000);
    let (manager, output) = (
        program.global("zwlr_screencopy_manager_v1"),
        program.global("wl_output"),
    );
    // A part of the screen.
    let frame = program.id();
    program.send(
        manager,
        1,
        ints([frame as i32, 0, output as i32, 5, 100, 50, 40]),
    );
    desktop.talk(&mut program);
    let wanted = program.last(frame, 0).unwrap();
    assert_eq!((wanted.int(1), wanted.int(2), wanted.int(3)), (50, 40, 200));
    let (buffer, memory) = program.shared_buffer(50, 40, 0);
    program.send(frame, 0, ints([buffer as i32]));
    desktop.talk(&mut program);
    assert!(program.last(frame, 2).is_some(), "it is ready");
    is(&memory, 50, (1, 5), 0x10_1010);
    is(&memory, 50, (6, 5), 0x00_ff00);
    is(&memory, 50, (30, 5), 0xff_0000);

    // All of it, once there is something new.
    let shoot = |program: &mut Program| {
        let frame = program.id();
        program.send(manager, 0, ints([frame as i32, 0, output as i32]));
        let (buffer, memory) = program.shared_buffer(400, 300, 0);
        program.send(frame, 2, ints([buffer as i32]));
        (frame, memory)
    };
    // Smithay draws the first frames of a surface once more.
    desktop.settle();
    let first = shoot(&mut program);
    desktop.talk(&mut program);
    let (frame, memory) = shoot(&mut program);
    desktop.talk(&mut program);
    assert!(program.last(first.0, 2).is_some());
    assert!(program.last(frame, 2).is_none(), "nothing changed");
    desktop.fill(&mut program, window, 0xff00_00ff);
    desktop.talk(&mut program);
    assert!(program.last(frame, 2).is_some());
    is(&memory, 400, (200, 150), 0x00_00ff);
    assert!(desktop.state.captures.making.is_none());
}

#[test]
fn a_hidden_window_is_recorded_and_a_private_one_is_not() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    desktop.eval("hl.window_rule({ match = { class = 'secret' }, no_screen_share = true })");
    let mut program = desktop.connect();
    let list = program.global("ext_foreign_toplevel_list_v1");
    let sources = program.global("ext_foreign_toplevel_image_capture_source_manager_v1");
    let manager = program.global("ext_image_copy_capture_manager_v1");
    desktop.window(&mut program, "red", 0xffff_0000);
    let shown = program.last(list, 0).unwrap().int(0);
    desktop.eval("hl.dispatch(hl.dsp.focus({ workspace = 5 }))");
    let (source, session) = (program.id(), program.id());
    program.send(sources, 0, ints([source as i32, shown]));
    program.send(manager, 0, ints([session as i32, source as i32, 0]));
    desktop.talk(&mut program);
    let size = program.last(session, 0).unwrap().clone();
    assert_eq!((size.int(0), size.int(1)), (376, 276));
    assert!(program.last(session, 4).is_some(), "it knows all it needs");
    let frame = program.id();
    program.send(session, 0, ints([frame as i32]));
    let (buffer, memory) = program.shared_buffer(376, 276, 0);
    program.send(frame, 1, ints([buffer as i32]));
    program.send(frame, 3, vec![]);
    desktop.talk(&mut program);
    assert!(program.last(frame, 3).is_some(), "it is ready");
    is(&memory, 376, (0, 0), 0xff_0000);
    is(&memory, 376, (375, 275), 0xff_0000);

    desktop.window(&mut program, "secret", 0xffff_ffff);
    let output = program.global("wl_output");
    let (screencopy, frame) = (program.global("zwlr_screencopy_manager_v1"), program.id());
    program.send(screencopy, 0, ints([frame as i32, 0, output as i32]));
    let (buffer, memory) = program.shared_buffer(400, 300, 0);
    program.send(frame, 0, ints([buffer as i32]));
    desktop.talk(&mut program);
    assert!(program.last(frame, 2).is_some());
    is(&memory, 400, (200, 150), 0);
    assert!(
        alike(desktop.picture()[150][200], 0xff_ffff),
        "the owner sees it"
    );
}

#[test]
fn a_taskbar_knows_and_steers_windows() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let first = desktop.window(&mut program, "first", 0xffff_0000);
    let mut bar = desktop.connect();
    let manager = bar.global("zwlr_foreign_toplevel_manager_v1");
    let seat = bar.global("wl_seat");
    desktop.talk(&mut bar);
    let handle = bar.last(manager, 0).unwrap().int(0) as u32;
    assert_eq!(bar.last(handle, 1).unwrap().text(0), "first");
    let states = |bar: &Program| {
        let told = bar.last(handle, 4).unwrap();
        (0..told.int(0) / 4)
            .map(|n| told.int(1 + n as usize))
            .collect::<Vec<_>>()
    };
    assert_eq!(states(&bar), [2]);
    desktop.window(&mut program, "second", 0xffff_ffff);
    desktop.talk(&mut bar);
    assert_eq!(states(&bar), [0; 0]);
    bar.send(handle, 2, vec![]);
    desktop.talk(&mut bar);
    assert_eq!(states(&bar), [1]);
    assert_eq!(desktop.ask("hl.get_workspace(1).windows"), "1");
    bar.send(handle, 4, ints([seat as i32]));
    desktop.talk(&mut bar);
    assert_eq!(states(&bar), [2]);
    assert_eq!(desktop.ask("hl.get_active_window().class"), "first");
    bar.send(handle, 0, vec![]);
    desktop.talk(&mut bar);
    assert_eq!(states(&bar), [0, 2]);
    bar.send(handle, 5, vec![]);
    desktop.talk(&mut program);
    assert!(
        program.last(first.top, 1).is_some(),
        "it was asked to close"
    );
    drop(program);
    desktop.talk(&mut bar);
    assert!(bar.last(handle, 6).is_some());
}

#[test]
fn a_workspace_that_is_not_shown_is_recorded_with_or_without_what_is_around_it() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let spaces = program.global("ext_workspace_manager_v1");
    let sources = program.global("hyprland_workspace_image_capture_source_manager_v1");
    let manager = program.global("ext_image_copy_capture_manager_v1");
    desktop.eval("hl.dispatch(hl.dsp.focus({ workspace = 4 }))");
    desktop.window(&mut program, "red", 0xffff_0000);
    desktop.eval("hl.dispatch(hl.dsp.focus({ workspace = 1 }))");
    desktop.talk(&mut program);
    let own = program
        .heard
        .iter()
        .filter(|h| h.object == spaces && h.event == 1);
    let all: Vec<u32> = own.map(|h| h.int(0) as u32).collect();
    let named = |name: &str| {
        all.iter()
            .rev()
            .find(|s| program.last(**s, 1).unwrap().text(0) == name)
    };
    let four = *named("4").unwrap();
    for (mode, around) in [(0, 0), (1, 0x10_1010)] {
        let (source, session, frame) = (program.id(), program.id(), program.id());
        program.send(sources, 0, ints([source as i32, four as i32, mode]));
        program.send(manager, 0, ints([session as i32, source as i32, 0]));
        desktop.talk(&mut program);
        let size = program.last(session, 0).unwrap().clone();
        assert_eq!((size.int(0), size.int(1)), (400, 300));
        program.send(session, 0, ints([frame as i32]));
        let (buffer, memory) = program.shared_buffer(400, 300, 0x00ab_cdef);
        program.send(frame, 1, ints([buffer as i32]));
        program.send(frame, 3, vec![]);
        desktop.talk(&mut program);
        assert!(program.last(frame, 3).is_some(), "it is ready");
        is(&memory, 400, (200, 150), 0xff_0000);
        is(&memory, 400, (11, 150), 0x00_00ff);
        is(&memory, 400, (3, 3), around);
    }
    assert_eq!(desktop.ask("hl.get_active_workspace().id"), "1");
}

#[test]
fn a_taskbar_knows_and_shows_workspaces() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut bar = desktop.connect();
    let manager = bar.global("ext_workspace_manager_v1");
    desktop.talk(&mut bar);
    desktop.eval("hl.dispatch(hl.dsp.focus({ workspace = 4 }))");
    let mut program = desktop.connect();
    desktop.window(&mut program, "one", 0xffff_0000);
    desktop.eval("hl.dispatch(hl.dsp.focus({ workspace = 1 }))");
    desktop.talk(&mut bar);
    let own = bar
        .heard
        .iter()
        .filter(|h| h.object == manager && h.event == 1);
    let spaces: Vec<u32> = own.map(|h| h.int(0) as u32).collect();
    let named = |name: &str| {
        spaces
            .iter()
            .rev()
            .find(|s| bar.last(**s, 1).unwrap().text(0) == name)
    };
    let four = *named("4").unwrap();
    assert_eq!(bar.last(four, 3).unwrap().int(0), 0);
    bar.send(four, 1, vec![]);
    desktop.talk(&mut bar);
    assert_eq!(
        desktop.ask("hl.get_active_workspace().id"),
        "1",
        "it said nothing of the end"
    );
    bar.send(manager, 0, vec![]);
    desktop.talk(&mut bar);
    assert_eq!(desktop.ask("hl.get_active_workspace().id"), "4");
    assert_eq!(bar.last(four, 3).unwrap().int(0), 1);
}

#[test]
fn a_program_sets_up_monitors() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let manager = program.global("zwlr_output_manager_v1");
    desktop.talk(&mut program);
    let head = program.last(manager, 0).unwrap().int(0);
    assert_eq!(program.last(head as u32, 0).unwrap().text(0), "TEST");
    let old = program.last(manager, 1).unwrap().int(0);
    let plan = |program: &mut Program, serial: i32, scale: f64| {
        let (setup, own) = (program.id(), program.id());
        program.send(manager, 0, ints([setup as i32, serial]));
        program.send(setup, 0, ints([own as i32, head]));
        program.send(own, 1, ints([800, 600, 75_000]));
        program.send(own, 4, ints([fixed(scale)]));
        program.send(setup, 2, vec![]);
        setup
    };
    let setup = plan(&mut program, old, 2.);
    desktop.talk(&mut program);
    assert!(program.last(setup, 0).is_some(), "it worked");
    assert_eq!(desktop.ask("hl.get_monitors()[1].scale"), "2");
    assert_eq!(desktop.ask("hl.get_monitors()[1].width"), "800");
    assert_eq!(program.last(head as u32, 8).unwrap().int(0), fixed(2.));
    let setup = plan(&mut program, old, 1.);
    desktop.talk(&mut program);
    assert!(
        program.last(setup, 2).is_some(),
        "it knew only how things were before"
    );
    // The last monitor stays on.
    let (setup, serial) = (program.id(), program.last(manager, 1).unwrap().int(0));
    program.send(manager, 0, ints([setup as i32, serial]));
    program.send(setup, 1, ints([head]));
    program.send(setup, 2, vec![]);
    desktop.talk(&mut program);
    assert!(program.last(setup, 1).is_some());

    let (powers, output) = (
        program.global("zwlr_output_power_manager_v1"),
        program.global("wl_output"),
    );
    let power = program.id();
    program.send(powers, 0, ints([power as i32, output as i32]));
    desktop.talk(&mut program);
    assert_eq!(program.last(power, 0).unwrap().int(0), 1);
    program.send(power, 0, ints([0]));
    desktop.talk(&mut program);
    assert_eq!(program.last(power, 0).unwrap().int(0), 0);
    assert_eq!(
        desktop.ask("tostring(hl.get_monitors()[1].dpms_status)"),
        "false"
    );
}

#[test]
fn a_remote_mouse_moves_clicks_and_lets_go() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let (seat, pointer) = (program.global("wl_seat"), program.id());
    program.send(seat, 0, ints([pointer as i32]));
    desktop.window(&mut program, "left", 0xffff_0000);
    desktop.window(&mut program, "right", 0xffff_ffff);
    let mut remote = desktop.connect();
    let (manager, mouse) = (
        remote.global("zwlr_virtual_pointer_manager_v1"),
        remote.id(),
    );
    remote.send(manager, 0, ints([0, mouse as i32]));
    remote.send(mouse, 1, ints([0, 1, 1, 4, 2]));
    remote.send(mouse, 4, vec![]);
    desktop.talk(&mut remote);
    let at = desktop.state.pointer.current_location();
    assert_eq!((at.x, at.y), (100., 150.));
    remote.send(mouse, 2, ints([0, LEFT, 1]));
    desktop.talk(&mut remote);
    assert_eq!(desktop.ask("hl.get_active_window().class"), "left");
    drop(remote);
    desktop.talk(&mut program);
    let last = program.last(pointer, 3).unwrap();
    assert_eq!(
        (last.int(2), last.int(3)),
        (LEFT, 0),
        "the button came up with the program's end"
    );
}

#[test]
fn keys_press_the_shortcuts_of_programs() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let (manager, shortcut) = (
        program.global("hyprland_global_shortcuts_manager_v1"),
        program.id(),
    );
    let named = [Text("talk"), Text("chat"), Text("Push to talk"), Text("")];
    let mut arguments = ints([shortcut as i32]);
    arguments.extend(named);
    program.send(manager, 0, arguments);
    desktop.talk(&mut program);
    desktop.eval("hl.bind('F5', hl.dsp.global('chat:talk'))");
    let key = (63_u32 + 8).into();
    desktop.state.key(key, true, "test");
    desktop.talk(&mut program);
    assert!(program.last(shortcut, 0).is_some());
    assert!(program.last(shortcut, 1).is_none());
    desktop.state.key(key, false, "test");
    desktop.talk(&mut program);
    assert!(program.last(shortcut, 1).is_some());
}

#[test]
fn a_program_makes_its_window_see_through() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let window = desktop.window(&mut program, "white", 0xffff_ffff);
    let (manager, look) = (program.global("hyprland_surface_manager_v1"), program.id());
    program.send(manager, 0, ints([look as i32, window.surface as i32]));
    program.send(look, 0, ints([fixed(0.5)]));
    desktop.talk(&mut program);
    let half = desktop.picture()[150][200];
    assert!(alike(half, 0x88_8888), "{half:06x}");
    program.send(look, 1, vec![]);
    desktop.talk(&mut program);
    assert!(alike(desktop.picture()[150][200], 0xff_ffff));
}

#[test]
fn a_picture_of_a_part_that_is_gone_fails() {
    let Some(mut desktop) = Desktop::new(PLAIN) else {
        return;
    };
    let mut program = desktop.connect();
    let window = desktop.window(&mut program, "red", 0xffff_0000);
    let manager = program.global("zwlr_screencopy_manager_v1");
    let output = program.global("wl_output");
    desktop.settle();
    let shoot = |program: &mut Program| {
        let frame = program.id();
        let part = [frame as i32, 0, output as i32, 300, 200, 100, 100];
        program.send(manager, 1, ints(part));
        let (buffer, _) = program.shared_buffer(100, 100, 0);
        program.send(frame, 2, ints([buffer as i32]));
        frame
    };
    shoot(&mut program);
    desktop.talk(&mut program);
    let frame = shoot(&mut program);
    desktop.talk(&mut program);
    assert!(program.last(frame, 2).is_none(), "it waits");
    desktop.eval("hl.monitor({ output = '', mode = '320x240', position = '0x0', scale = 1 })");
    desktop.fill(&mut program, window, 0xff00_00ff);
    desktop.talk(&mut program);
    assert_eq!(desktop.ask("hl.get_active_monitor().width"), "320");
    assert!(program.last(frame, 2).is_none());
    assert!(program.last(frame, 3).is_some(), "it failed");
}

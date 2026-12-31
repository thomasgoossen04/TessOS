//! A small Wayland program for tests, and a compositor in memory for it. Both run in the test
//! itself, and what the compositor draws is read from its own buffers.
#![expect(
    clippy::unwrap_used,
    reason = "a test fails where something is missing"
)]

use std::collections::BTreeMap;
use std::fs::File as Memory;
use std::io::{IoSlice, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ExportMem;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::rustix::{fs, io, net};
use smithay::reexports::wayland_server::Display;
use smithay::utils::{Point, Rectangle};

use crate::backend::Backend;
use crate::state::{ClientState, Setup, State};

pub(crate) enum Arg<'a> {
    Int(i32),
    Text(&'a str),
    File(OwnedFd),
}
use Arg::{File, Int, Text};

/// What the compositor sent: to which object, which event, and its arguments.
#[derive(Debug, Clone)]
pub(crate) struct Heard {
    pub(crate) object: u32,
    pub(crate) event: u16,
    pub(crate) data: Vec<u8>,
}

impl Heard {
    pub(crate) fn int(&self, at: usize) -> i32 {
        let word = self.data.get(at * 4..at * 4 + 4).unwrap();
        i32::from_ne_bytes(word.try_into().unwrap())
    }

    /// A text that starts at a word.
    pub(crate) fn text(&self, at: usize) -> String {
        let len = self.int(at) as usize;
        let from = at * 4 + 4;
        String::from_utf8(self.data[from..from + len - 1].to_vec()).unwrap()
    }
}

pub(crate) struct Program {
    stream: UnixStream,
    last: u32,
    unread: Vec<u8>,
    /// Every event so far.
    pub(crate) heard: Vec<Heard>,
    globals: BTreeMap<String, (i32, i32)>,
    bound: BTreeMap<String, u32>,
}

/// A window or a panel of a program.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shown {
    pub(crate) surface: u32,
    pub(crate) role: u32,
    pub(crate) top: u32,
}

impl Program {
    pub(crate) fn send(&mut self, object: u32, request: u16, args: Vec<Arg>) {
        let (mut body, mut file) = (Vec::new(), None);
        for arg in args {
            match arg {
                Int(n) => body.extend(n.to_ne_bytes()),
                Text(text) => {
                    body.extend((text.len() as u32 + 1).to_ne_bytes());
                    body.extend(text.as_bytes());
                    body.push(0);
                    body.resize(body.len().next_multiple_of(4), 0);
                }
                File(fd) => file = Some(fd),
            }
        }
        let mut all = object.to_ne_bytes().to_vec();
        all.extend((((body.len() as u32 + 8) << 16) | u32::from(request)).to_ne_bytes());
        all.extend(body);
        let mut space = [std::mem::MaybeUninit::uninit(); 64];
        let mut more = net::SendAncillaryBuffer::new(&mut space);
        let files: Vec<_> = file.iter().map(|fd| fd.as_fd()).collect();
        if !files.is_empty() {
            assert!(more.push(net::SendAncillaryMessage::ScmRights(&files)));
        }
        let flags = net::SendFlags::empty();
        let sent = net::sendmsg(&self.stream, &[IoSlice::new(&all)], &mut more, flags).unwrap();
        assert_eq!(sent, all.len());
    }

    /// A number for an object that a request makes.
    pub(crate) fn id(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    /// The object of a global, bound when it is first asked for.
    pub(crate) fn global(&mut self, name: &str) -> u32 {
        if let Some(id) = self.bound.get(name) {
            return *id;
        }
        let (number, version) = self.globals[name];
        let id = self.id();
        self.send(
            2,
            0,
            vec![Int(number), Text(name), Int(version), Int(id as i32)],
        );
        self.bound.insert(name.into(), id);
        id
    }

    fn read(&mut self) {
        let mut part = [0; 65536];
        while let Ok(n @ 1..) = self.stream.read(&mut part) {
            self.unread.extend_from_slice(&part[..n]);
        }
        while self.unread.len() >= 8 {
            let word = |at: usize| u32::from_ne_bytes(self.unread[at..at + 4].try_into().unwrap());
            let (object, second) = (word(0), word(4));
            let size = (second >> 16) as usize;
            if self.unread.len() < size {
                break;
            }
            let data = self.unread[8..size].to_vec();
            self.unread.drain(..size);
            let event = second as u16;
            let heard = Heard {
                object,
                event,
                data,
            };
            match (object, event) {
                (1, 0) => panic!("the compositor says: {}", heard.text(2)),
                (2, 0) => {
                    let name = heard.text(1);
                    let version = heard.int(2 + (name.len() + 1).div_ceil(4));
                    self.globals.insert(name, (heard.int(0), version));
                }
                _ => {}
            }
            self.heard.push(heard);
        }
    }

    pub(crate) fn last(&self, object: u32, event: u16) -> Option<&Heard> {
        self.heard
            .iter()
            .rev()
            .find(|h| h.object == object && h.event == event)
    }

    pub(crate) fn surface(&mut self) -> u32 {
        let (compositor, id) = (self.global("wl_compositor"), self.id());
        self.send(compositor, 0, vec![Int(id as i32)]);
        id
    }

    /// A picture in one color, `0xAARRGGBB`.
    pub(crate) fn buffer(&mut self, w: i32, h: i32, color: u32) -> u32 {
        self.shared_buffer(w, h, color).0
    }

    /// The same with its memory, to see what is drawn into it.
    pub(crate) fn shared_buffer(&mut self, w: i32, h: i32, color: u32) -> (u32, Memory) {
        let pixels = color.to_ne_bytes().repeat((w * h) as usize);
        let file = fs::memfd_create(c"test", fs::MemfdFlags::CLOEXEC).unwrap();
        let mut left = &pixels[..];
        while !left.is_empty() {
            left = &left[io::write(&file, left).unwrap()..];
        }
        let own = Memory::from(file.try_clone().unwrap());
        let (shm, pool, id) = (self.global("wl_shm"), self.id(), self.id());
        self.send(shm, 0, vec![Int(pool as i32), File(file), Int(w * h * 4)]);
        self.send(
            pool,
            0,
            vec![Int(id as i32), Int(0), Int(w), Int(h), Int(w * 4), Int(0)],
        );
        (id, own)
    }

    pub(crate) fn attach(&mut self, surface: u32, w: i32, h: i32, color: u32) {
        let buffer = self.buffer(w, h, color);
        self.send(surface, 1, vec![Int(buffer as i32), Int(0), Int(0)]);
        self.send(surface, 9, vec![Int(0), Int(0), Int(w), Int(h)]);
        self.send(surface, 6, vec![]);
    }
}

/// A compositor with one screen in memory.
pub(crate) struct Desktop {
    events: EventLoop<'static, State>,
    pub(crate) state: State,
}

impl Desktop {
    /// `None` on a computer without a graphics card, where nothing of this can run.
    pub(crate) fn new(config: &str) -> Option<Desktop> {
        let Ok((backend, gfx)) = Backend::headless() else {
            return None;
        };
        let events = EventLoop::try_new().unwrap();
        let mut state = State::new(Setup {
            display: Display::new().unwrap(),
            handle: events.handle(),
            signal: events.get_signal(),
            backend,
            gfx,
        })
        .unwrap();
        state.backend.add_virtual(Some("TEST"), (400, 300));
        state.offer_buffers();
        state.config_file = "/nonexistent/hyprland.lua".into();
        state.load_config();
        state.config.errors.clear();
        state.set_error(None);
        // The arrow would be in the way of what a test looks at.
        state.pointer.set_location((398., 298.).into());
        let mut desktop = Desktop { events, state };
        desktop.eval("hl.config({ animations = { enabled = false } })");
        desktop.eval(config);
        desktop.settle();
        Some(desktop)
    }

    pub(crate) fn eval(&mut self, code: &str) {
        let lua = self.state.lua.clone();
        lua.run(&mut self.state, code, "test").unwrap();
        assert!(
            self.state.config.errors.is_empty(),
            "{:?}",
            self.state.config.errors
        );
        self.settle();
    }

    /// What the config answers to an expression.
    pub(crate) fn ask(&mut self, code: &str) -> String {
        let lua = self.state.lua.clone();
        let answer = lua
            .run(&mut self.state, &format!("return {code}"), "test")
            .unwrap();
        answer.text().unwrap_or_default()
    }

    pub(crate) fn step(&mut self) {
        self.events
            .dispatch(Some(Duration::from_millis(1)), &mut self.state)
            .unwrap();
        self.state.settle();
    }

    pub(crate) fn settle(&mut self) {
        for _ in 0..12 {
            self.step();
        }
    }

    pub(crate) fn connect(&mut self) -> Program {
        let (own, theirs) = UnixStream::pair().unwrap();
        own.set_nonblocking(true).unwrap();
        self.state
            .dh
            .insert_client(theirs, Arc::new(ClientState::default()))
            .unwrap();
        let mut program = Program {
            stream: own,
            last: 2,
            unread: Vec::new(),
            heard: Vec::new(),
            globals: BTreeMap::new(),
            bound: BTreeMap::new(),
        };
        program.send(1, 1, vec![Int(2)]);
        self.talk(&mut program);
        program
    }

    /// Lets the compositor and a program answer each other.
    pub(crate) fn talk(&mut self, program: &mut Program) {
        for _ in 0..3 {
            self.settle();
            program.read();
        }
    }

    /// Opens a window in one color, with the size it is given.
    pub(crate) fn window(&mut self, program: &mut Program, class: &str, color: u32) -> Shown {
        let (surface, base) = (program.surface(), program.global("xdg_wm_base"));
        let (role, top) = (program.id(), program.id());
        program.send(base, 2, vec![Int(role as i32), Int(surface as i32)]);
        program.send(role, 1, vec![Int(top as i32)]);
        program.send(top, 3, vec![Text(class)]);
        program.send(top, 2, vec![Text(class)]);
        program.send(surface, 6, vec![]);
        self.talk(program);
        let window = Shown { surface, role, top };
        self.fill(program, window, color);
        window
    }

    /// Draws a window again in the size the compositor wants.
    pub(crate) fn fill(&mut self, program: &mut Program, window: Shown, color: u32) {
        let serial = program.last(window.role, 0).unwrap().int(0);
        let size = program
            .last(window.top, 0)
            .map(|h| (h.int(0), h.int(1)))
            .unwrap();
        let (w, h) = if size.0 > 0 { size } else { (100, 80) };
        program.send(window.role, 4, vec![Int(serial)]);
        program.attach(window.surface, w, h, color);
        self.talk(program);
    }

    /// The picture on the screen as rows of `0xRRGGBB`.
    pub(crate) fn picture(&mut self) -> Vec<Vec<u32>> {
        self.settle();
        let texture = self.state.backend.picture("TEST").unwrap();
        let (w, h) = (400, 300);
        let area = Rectangle::new(Point::from((0, 0)), (w, h).into());
        let renderer = &mut self.state.gfx.renderer;
        let mapping = renderer
            .copy_texture(&texture, area, Fourcc::Abgr8888)
            .unwrap();
        let bytes = renderer.map_texture(&mapping).unwrap();
        let pixel = |p: &[u8]| (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
        let rows = bytes.chunks_exact(w as usize * 4);
        rows.map(|row| row.as_chunks::<4>().0.iter().map(|p| pixel(p)).collect())
            .collect()
    }
}

/// The color at a place of a picture in memory.
pub(crate) fn color_at(memory: &Memory, w: i32, x: i32, y: i32) -> u32 {
    let mut pixel = [0; 4];
    memory
        .read_exact_at(&mut pixel, ((y * w + x) * 4) as u64)
        .unwrap();
    u32::from_ne_bytes(pixel) & 0xff_ffff
}

/// Whether two colors look the same.
pub(crate) fn alike(a: u32, b: u32) -> bool {
    let part = |c: u32, at: u32| ((c >> at) & 0xff) as i32;
    [0, 8, 16]
        .iter()
        .all(|at| (part(a, *at) - part(b, *at)).abs() <= 4)
}

mod protocols;

mod tests {
    use super::*;

    pub(super) const PLAIN: &str = "hl.config({
        general = { gaps_in = 0, gaps_out = 10, border_size = 2,
            col = { active_border = 'rgb(00ff00)', inactive_border = 'rgb(0000ff)' } },
        decoration = { rounding = 0, blur = { enabled = false }, shadow = { enabled = false } },
        input = { follow_mouse = 0 }, misc = { background_color = 'rgb(101010)' },
    })";

    #[track_caller]
    fn shows(picture: &[Vec<u32>], x: usize, y: usize, color: u32) {
        let is = picture[y][x];
        assert!(
            alike(is, color),
            "{is:06x} at {x},{y} instead of {color:06x}"
        );
    }

    #[test]
    fn windows_tile_with_borders_and_gaps() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        let first = desktop.window(&mut program, "red", 0xffff_0000);
        let picture = desktop.picture();
        shows(&picture, 5, 5, 0x10_1010);
        shows(&picture, 11, 150, 0x00_ff00);
        shows(&picture, 20, 20, 0xff_0000);
        shows(&picture, 387, 287, 0xff_0000);
        assert_eq!(desktop.ask("hl.get_active_window().class"), "red");

        desktop.window(&mut program, "white", 0xffff_ffff);
        desktop.fill(&mut program, first, 0xffff_0000);
        let picture = desktop.picture();
        shows(&picture, 100, 150, 0xff_0000);
        shows(&picture, 11, 150, 0x00_00ff);
        shows(&picture, 300, 150, 0xff_ffff);
        shows(&picture, 201, 150, 0x00_ff00);
        assert_eq!(desktop.ask("#hl.get_windows()"), "2");
    }

    #[test]
    fn what_the_config_made_can_be_changed_later() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.eval(
            "count = 0
             bind = hl.bind('SUPER + Q', function() count = count + 1 end, { description = 'one' })
             rule = hl.window_rule({ match = { class = 'loose' }, float = true })
             heard = hl.on('window.open', function() count = count + 10 end)",
        );
        let press = |desktop: &mut Desktop| {
            for (code, down) in [(SUPER, true), (Q, true), (Q, false), (SUPER, false)] {
                desktop.state.key(code.into(), down, "test");
            }
            desktop.settle();
        };
        press(&mut desktop);
        assert_eq!(desktop.ask("count .. bind.description"), "1one");
        desktop.eval("bind:set_enabled(false)");
        press(&mut desktop);
        assert_eq!(
            desktop.ask("count .. tostring(bind:is_enabled())"),
            "1false"
        );
        desktop.eval("bind:set_enabled(true)");
        press(&mut desktop);
        desktop.eval("hl.unbind(bind)");
        press(&mut desktop);
        assert_eq!(desktop.ask("count"), "2");

        desktop.eval("rule:set_enabled(false)");
        desktop.window(&mut program, "loose", 0xffff_ffff);
        assert_eq!(
            desktop.ask("tostring(hl.get_active_window().floating)"),
            "false"
        );
        assert_eq!(desktop.ask("count"), "12");
        desktop.eval("rule:set_enabled(true) heard:remove()");
        desktop.window(&mut program, "loose", 0xffff_ffff);
        assert_eq!(
            desktop.ask("tostring(hl.get_active_window().floating)"),
            "true"
        );
        assert_eq!(
            desktop.ask("count .. tostring(heard:is_active())"),
            "12false"
        );
    }

    #[test]
    fn workspaces_monitors_and_groups_have_methods() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        for name in ["a", "b", "c"] {
            desktop.window(&mut program, name, 0xffff_ffff);
        }
        desktop.eval(
            "function named(class) return hl.get_windows({ class = class })[1] end
             hl.dispatch(hl.dsp.group.toggle({ window = named('a') }))
             named('a').group:add(named('b'))
             named('a').group:add(named('c'), 1)",
        );
        let tabs = "(function() local all = '' for _, w in ipairs(named('a').group.members) do
             all = all .. w.class end return all end)()";
        assert_eq!(desktop.ask(tabs), "cab");
        assert_eq!(desktop.ask("#hl.get_active_workspace():get_groups()"), "1");
        assert_eq!(desktop.ask("hl.get_active_workspace().groups"), "1");
        desktop.eval("named('a').group:remove(1)");
        assert_eq!(desktop.ask(tabs), "ab");
        assert_eq!(desktop.ask("tostring(named('c').group)"), "nil");
        assert_eq!(desktop.ask("#hl.get_active_workspace():get_windows()"), "3");

        desktop.eval("hl.get_active_monitor():set_workspace(4)");
        assert_eq!(
            desktop.ask("hl.get_active_monitor().active_workspace.id"),
            "4"
        );
        assert_eq!(
            desktop.ask("hl.get_active_workspace().monitor.width"),
            "400"
        );
        desktop.eval("hl.get_active_monitor():set_special_workspace('special:x')");
        assert_eq!(
            desktop.ask("hl.get_active_special_workspace().name"),
            "special:x"
        );
        desktop.eval("hl.get_active_monitor():set_special_workspace(nil)");
        assert_eq!(
            desktop.ask("tostring(hl.get_active_special_workspace())"),
            "nil"
        );
    }

    #[test]
    fn the_shader_of_the_owner_changes_the_whole_picture() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.window(&mut program, "red", 0xffff_0000);
        let file = std::env::temp_dir().join(format!("tess-shader-{}.glsl", std::process::id()));
        let use_shader = |desktop: &mut Desktop, code: &str| {
            std::fs::write(&file, code).unwrap();
            desktop.eval("hl.config({ decoration = { screen_shader = '' } })");
            desktop.picture();
            let path = file.display();
            desktop.eval(&format!(
                "hl.config({{ decoration = {{ screen_shader = '{path}' }} }})"
            ));
        };
        // The upper half has red and blue the other way round.
        use_shader(
            &mut desktop,
            "#version 300 es
             precision mediump float;
             in vec2 v_texcoord;
             uniform sampler2D tex;
             out vec4 color;
             void main() {
                 vec4 was = texture(tex, v_texcoord);
                 color = v_texcoord.y < 0.5 ? was.bgra : was;
             }",
        );
        let picture = desktop.picture();
        shows(&picture, 200, 100, 0x00_00ff);
        shows(&picture, 200, 200, 0xff_0000);
        use_shader(
            &mut desktop,
            "precision mediump float;
             varying vec2 v_texcoord;
             uniform sampler2D tex;
             void main() { gl_FragColor = vec4(1.0) - texture2D(tex, v_texcoord).gbra; }",
        );
        let picture = desktop.picture();
        shows(&picture, 200, 100, 0xff_ff00);
        // One that doesn't work changes nothing, and `hyprctl configerrors` has it.
        std::fs::write(&file, "nonsense").unwrap();
        let path = file.display().to_string();
        let lua = desktop.state.lua.clone();
        let code = format!("hl.config({{ decoration = {{ screen_shader = '{path} ' }} }})");
        lua.run(&mut desktop.state, &code, "test").unwrap();
        shows(&desktop.picture(), 200, 100, 0xff_0000);
        assert!(!desktop.state.config.errors.is_empty());
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_window_that_closes_fades() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        let window = desktop.window(&mut program, "red", 0xffff_0000);
        shows(&desktop.picture(), 200, 150, 0xff_0000);
        desktop.eval(
            "hl.config({ animations = { enabled = true } })
             hl.animation({ leaf = 'fadeOut', enabled = true, speed = 5, bezier = 'default' })",
        );
        program.send(window.top, 0, vec![]);
        desktop.talk(&mut program);
        let red = |picture: Vec<Vec<u32>>| picture[150][200] >> 16;
        let start = std::time::Instant::now();
        let mut between = 0;
        loop {
            let now = red(desktop.picture());
            if now <= 0x10 {
                break;
            }
            between += usize::from(now < 0xf0);
            assert!(start.elapsed().as_secs() < 5, "it stays at {now:x}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(between > 2);
    }

    #[test]
    fn a_window_that_a_command_floats_chooses_its_size() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        // The program of this test is the test itself.
        let rules = crate::value::Value::Map(vec![("float".into(), true.into())]);
        desktop
            .state
            .exec_rules
            .push((std::process::id() as i32, rules));
        desktop.window(&mut program, "small", 0xff_0000);
        let own = desktop.state.desk.wins.first().unwrap();
        assert!(own.floating);
        assert_eq!((own.geo.w, own.geo.h), (100, 80));
    }

    #[test]
    fn a_floating_window_is_rounded_and_can_be_seen_through() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.eval(
            "hl.config({ decoration = { rounding = 20 }, general = { border_size = 0 } })
             hl.window_rule({ match = { class = 'top' }, float = true, size = '200 100',
                move = '100 100', opacity = 0.5 })",
        );
        desktop.window(&mut program, "under", 0xff00_00ff);
        desktop.window(&mut program, "top", 0xffff_0000);
        let picture = desktop.picture();
        shows(&picture, 101, 101, 0x00_00ff);
        shows(&picture, 200, 150, 0x80_0080);
        shows(&picture, 50, 50, 0x00_00ff);
        shows(&picture, 12, 12, 0x10_1010);
    }

    #[test]
    fn a_glow_fades_inward_from_the_edge_of_a_window() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.eval(
            "hl.config({ decoration = { glow = { enabled = true, range = 20, render_power = 1,
                color = 'rgba(00ff00ff)' } } })",
        );
        desktop.window(&mut program, "black", 0xff00_0000);
        let picture = desktop.picture();
        let green = |x: usize| picture[150][x] >> 8 & 0xff;
        assert!(green(13) > 0xd0, "{:x}", green(13));
        assert!((0x60..0xa0).contains(&green(22)), "{:x}", green(22));
        shows(&picture, 40, 150, 0x00_0000);
        shows(&picture, 200, 150, 0x00_0000);
        assert!(green(386) > 0xd0);

        desktop.eval("hl.config({ decoration = { glow = { enabled = false } } })");
        shows(&desktop.picture(), 13, 150, 0x00_0000);
    }

    #[test]
    fn a_shadow_is_moved_and_has_a_sharp_edge() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.eval(
            "hl.config({ general = { border_size = 0 }, decoration = { shadow = { enabled = true,
                range = 10, sharp = true, offset = '20 0', color = 'rgba(ff0000ff)' } } })
             hl.window_rule({ match = { class = 'top' }, float = true, size = '100 100',
                move = '100 100' })",
        );
        desktop.window(&mut program, "top", 0xffff_ffff);
        let picture = desktop.picture();
        shows(&picture, 150, 150, 0xff_ffff);
        shows(&picture, 225, 150, 0xff_0000);
        shows(&picture, 235, 150, 0x10_1010);
        shows(&picture, 95, 150, 0x10_1010);
        shows(&picture, 150, 105, 0xff_ffff);
        shows(&picture, 150, 95, 0xff_0000);

        desktop.eval("hl.config({ decoration = { shadow = { sharp = false, offset = '0 0' } } })");
        let red = desktop.picture()[150][95] >> 16 & 0xff;
        assert!((0x11..0xe0).contains(&red), "{red:x}: it fades");
    }

    #[test]
    fn a_tab_is_dragged_out_of_its_group_and_back_onto_the_tabs() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.eval(
            "function named(class) for _, w in ipairs(hl.get_windows()) do
                 if w.class == class then return w end end end",
        );
        desktop.window(&mut program, "a", 0xffff_0000);
        desktop.window(&mut program, "b", 0xff00_ff00);
        desktop.eval(
            "hl.dispatch(hl.dsp.group.toggle({ window = named('a') }))
             named('a').group:add(named('b'))",
        );
        let members = "#named('a').group.members";
        assert_eq!(desktop.ask(members), "2");
        let shown = desktop.state.desk.wins.iter().find(|w| w.class == "b");
        let geo = shown.unwrap().geo;
        // The tab of `b`, the second of two above the window.
        let tab = (f64::from(geo.x + geo.w * 3 / 4), f64::from(geo.y - 4));
        let drag = |desktop: &mut Desktop, from: (f64, f64), to: (f64, f64)| {
            desktop.state.move_to(from.into());
            desktop.state.button(0x110, true, "");
            desktop
                .state
                .move_to(((from.0 + to.0) / 2., (from.1 + to.1) / 2.).into());
            desktop.state.move_to(to.into());
            desktop.state.button(0x110, false, "");
            desktop.settle();
        };
        drag(&mut desktop, tab, (tab.0, tab.1 + 150.));
        assert_eq!(desktop.ask("tostring(named('b').group)"), "nil");
        assert_eq!(desktop.ask(members), "1");
        assert_eq!(desktop.ask("#hl.get_windows()"), "2");

        // Dropped on the tabs, it is one of them again.
        let a = desktop.state.desk.wins.iter().find(|w| w.class == "a");
        let a = a.unwrap().geo;
        let b = desktop.state.desk.wins.iter().find(|w| w.class == "b");
        let (b, id) = b.map(|w| (w.geo, w.id)).unwrap();
        let state = &mut desktop.state;
        state.move_to((f64::from(b.x + b.w / 2), f64::from(b.y + b.h / 2)).into());
        state.start_drag(id, None, false);
        state.move_to((200., 150.).into());
        state.move_to((f64::from(a.x + a.w / 2), f64::from(a.y - 4)).into());
        state.end_drag();
        desktop.settle();
        assert_eq!(
            desktop.ask(members),
            "2",
            "dropped on the tabs it joins again"
        );
    }

    const SUPER: u32 = 125 + 8;
    const Q: u32 = 16 + 8;

    #[test]
    fn shortcuts_run_and_programs_get_the_other_keys() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        let (seat, keys) = (program.global("wl_seat"), program.id());
        program.send(seat, 1, vec![Int(keys as i32)]);
        desktop.window(&mut program, "one", 0xffff_ffff);
        desktop.eval(
            "count, taps = 0, 0
             hl.bind('SUPER + Q', function() count = count + 1 end)
             hl.bind('SUPER + Super_L', function() taps = taps + 1 end, { release = true })",
        );
        let heard = |program: &Program| {
            let own = program
                .heard
                .iter()
                .filter(|h| h.object == keys && h.event == 3);
            own.map(|h| (h.int(2), h.int(3))).collect::<Vec<_>>()
        };
        for (code, down) in [(SUPER, true), (Q, true), (Q, false), (SUPER, false)] {
            desktop.state.key(code.into(), down, "test");
        }
        desktop.talk(&mut program);
        assert_eq!(desktop.ask("count .. ' ' .. taps"), "1 0");
        for (code, down) in [(SUPER, true), (SUPER, false), (Q, true), (Q, false)] {
            desktop.state.key(code.into(), down, "test");
        }
        desktop.talk(&mut program);
        assert_eq!(desktop.ask("count .. ' ' .. taps"), "1 1");
        assert!(heard(&program).ends_with(&[(16, 1), (16, 0)]));
        assert_eq!(
            heard(&program)
                .iter()
                .filter(|(code, _)| *code == 16)
                .count(),
            2
        );
    }

    const LEFT: u32 = 0x110;

    #[test]
    fn a_title_bar_moves_its_window_and_closes_it() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.eval(
            "hl.plugin.load('/usr/lib/tessos/tess-titlebars.so')
             hl.window_rule({ match = { class = '.*' }, float = true, size = '200 100', move = '50 80' })",
        );
        let window = desktop.window(&mut program, "bar", 0xffff_ffff);
        let at = "local w = hl.get_active_window() return w.at.x .. ' ' .. w.at.y";
        let place = |desktop: &mut Desktop| {
            let lua = desktop.state.lua.clone();
            lua.run(&mut desktop.state, at, "test")
                .unwrap()
                .text()
                .unwrap()
        };
        assert_eq!(place(&mut desktop), "50 80");
        desktop.state.move_to((120., 65.).into());
        desktop.state.button(LEFT, true, "test");
        desktop.state.move_to((130., 75.).into());
        desktop.state.move_to((160., 95.).into());
        desktop.state.button(LEFT, false, "test");
        desktop.settle();
        assert_ne!(place(&mut desktop), "50 80");
        let zone = |desktop: &Desktop, button| {
            let rows = 0..300;
            let mut spots = rows.flat_map(|y| (0..400).map(move |x| (f64::from(x), f64::from(y))));
            spots.find(|at| {
                let zone = desktop.state.zone((*at).into());
                matches!(zone, Some((_, crate::input::Zone::Bar(Some(b)))) if b == button)
            })
        };
        let close = zone(&desktop, crate::titlebar::Button::Close).unwrap();
        desktop.state.move_to((close.0 + 3., close.1 + 3.).into());
        desktop.state.button(LEFT, true, "test");
        desktop.state.button(LEFT, false, "test");
        desktop.talk(&mut program);
        assert!(
            program.last(window.top, 1).is_some(),
            "the window was asked to close"
        );
    }

    #[test]
    fn glass_blurs_what_is_behind_it() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.eval(
            "hl.config({ general = { border_size = 0, gaps_out = 0 },
                decoration = { blur = { enabled = true, size = 6, passes = 2, noise = 0, contrast = 1,
                    brightness = 1, vibrancy = 0 } } })
             hl.window_rule({ match = { class = 'glass' }, float = true, size = '200 200', move = '100 50' })",
        );
        let left = desktop.window(&mut program, "left", 0xff00_0000);
        desktop.window(&mut program, "right", 0xffff_ffff);
        desktop.fill(&mut program, left, 0xff00_0000);
        // Without a color of its own, so that only the glass shows.
        desktop.window(&mut program, "glass", 0x0101_0101);
        let picture = desktop.picture();
        shows(&picture, 190, 20, 0x00_0000);
        shows(&picture, 210, 20, 0xff_ffff);
        let gray = |x: usize| picture[150][x] & 0xff;
        assert!((90..166).contains(&gray(200)), "{}", gray(200));
        assert!(
            gray(110) < 30 && gray(290) > 225,
            "{} {}",
            gray(110),
            gray(290)
        );
        assert!((170..=230).all(|x| gray(x) <= gray(x + 1) + 2));
    }

    #[test]
    fn a_locked_screen_shows_nothing_else() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        desktop.window(&mut program, "secret", 0xffff_0000);
        let mut locker = desktop.connect();
        let (manager, lock) = (locker.global("ext_session_lock_manager_v1"), locker.id());
        locker.send(manager, 1, vec![Int(lock as i32)]);
        desktop.talk(&mut locker);
        assert!(
            locker.last(lock, 0).is_some(),
            "it hears that the screen is locked"
        );
        let red = |picture: Vec<Vec<u32>>| picture.iter().flatten().any(|c| *c == 0xff_0000);
        assert!(!red(desktop.picture()));

        let (surface, output) = (locker.surface(), locker.global("wl_output"));
        let own = locker.id();
        locker.send(
            lock,
            1,
            vec![Int(own as i32), Int(surface as i32), Int(output as i32)],
        );
        desktop.talk(&mut locker);
        let size = locker.last(own, 0).unwrap().clone();
        assert_eq!((size.int(1), size.int(2)), (400, 300));
        locker.send(own, 1, vec![Int(size.int(0))]);
        locker.attach(surface, 400, 300, 0xff12_3456);
        desktop.talk(&mut locker);
        shows(&desktop.picture(), 200, 150, 0x12_3456);
        // Its end leaves the screen locked.
        drop(locker);
        desktop.settle();
        assert!(!red(desktop.picture()));
        assert!(desktop.state.lock.on);
    }

    #[test]
    fn panels_keep_windows_off_their_space() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        let (shell, surface, role) = (
            program.global("zwlr_layer_shell_v1"),
            program.surface(),
            program.id(),
        );
        let args = vec![
            Int(role as i32),
            Int(surface as i32),
            Int(0),
            Int(2),
            Text("bar"),
        ];
        program.send(shell, 0, args);
        program.send(role, 0, vec![Int(0), Int(30)]);
        program.send(role, 1, vec![Int(1 | 4 | 8)]);
        program.send(role, 2, vec![Int(30)]);
        program.send(surface, 6, vec![]);
        desktop.talk(&mut program);
        let told = program.last(role, 0).unwrap().clone();
        assert_eq!((told.int(1), told.int(2)), (400, 30));
        program.send(role, 6, vec![Int(told.int(0))]);
        program.attach(surface, 400, 30, 0xffff_ff00);
        desktop.window(&mut program, "red", 0xffff_0000);
        let picture = desktop.picture();
        shows(&picture, 200, 15, 0xff_ff00);
        shows(&picture, 200, 35, 0x10_1010);
        shows(&picture, 200, 45, 0xff_0000);
        assert_eq!(desktop.ask("hl.get_active_window().at.y"), "42");
        desktop.eval("hl.dispatch(hl.dsp.window.fullscreen())");
        assert_eq!(desktop.ask("hl.get_active_window().size.y"), "300");
    }

    #[test]
    fn colors_of_a_screen_in_memory_cannot_be_set() {
        let Some(mut desktop) = Desktop::new(PLAIN) else {
            return;
        };
        let mut program = desktop.connect();
        let (manager, output) = (
            program.global("zwlr_gamma_control_manager_v1"),
            program.global("wl_output"),
        );
        let control = program.id();
        program.send(manager, 0, vec![Int(control as i32), Int(output as i32)]);
        desktop.talk(&mut program);
        assert!(program.last(control, 1).is_some());
    }
}

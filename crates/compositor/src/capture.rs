//! Pictures of monitors and windows for other programs: screenshots, recording and screen sharing.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::GlesTexture;
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::foreign_toplevel_list::v1::server::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1;
use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::{
    ext_foreign_toplevel_image_capture_source_manager_v1::{
        self as window_sources, ExtForeignToplevelImageCaptureSourceManagerV1 as WindowSources,
    },
    ext_image_capture_source_v1::ExtImageCaptureSourceV1 as ImageSource,
    ext_output_image_capture_source_manager_v1::{
        self as output_sources, ExtOutputImageCaptureSourceManagerV1 as OutputSources,
    },
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::{
        self as cursor_session, ExtImageCopyCaptureCursorSessionV1 as CursorSession,
    },
    ext_image_copy_capture_frame_v1::{
        self as ext_frame, ExtImageCopyCaptureFrameV1 as ExtFrame, FailureReason,
    },
    ext_image_copy_capture_manager_v1::{
        self as ext_manager, ExtImageCopyCaptureManagerV1 as ExtManager, Options,
    },
    ext_image_copy_capture_session_v1::{
        self as ext_session, ExtImageCopyCaptureSessionV1 as ExtSession,
    },
};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1::{self as wlr_frame, ZwlrScreencopyFrameV1 as WlrFrame},
    zwlr_screencopy_manager_v1::{self as wlr_manager, ZwlrScreencopyManagerV1 as WlrManager},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::{wl_output, wl_shm};
use smithay::reexports::wayland_server::{DisplayHandle, Resource, WEnum};
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::{with_buffer_contents, with_buffer_contents_mut};

use crate::desk::{Rect, WinId, Ws};
use crate::paint::{Part, settle_frost};
use crate::state::State;
use crate::wayland::Trusted;
use crate::wayland::export::{
    hyprland_toplevel_export_frame_v1::{
        self as own_frame, HyprlandToplevelExportFrameV1 as OwnFrame,
    },
    hyprland_toplevel_export_manager_v1::{
        self as own_manager, HyprlandToplevelExportManagerV1 as OwnManager,
    },
};
use crate::wayland::workspace_source::hyprland_workspace_image_capture_source_manager_v1::{
    self as space_sources, CaptureMode,
    HyprlandWorkspaceImageCaptureSourceManagerV1 as SpaceSources,
};

/// How many programs and what they see are remembered.
const MOST_SEEN: usize = 32;

type Pixels = Rectangle<i32, Buffer>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    Screen(String),
    Window(WinId),
    /// With the panels and the wallpaper of its monitor, or only its windows.
    Workspace(Ws, bool),
    /// What a program asked for that isn't there.
    Nothing,
}

/// A picture that a program waits for.
pub(crate) struct Shot {
    source: Source,
    /// The part of it, or all.
    area: Option<Pixels>,
    pointer: bool,
    buffer: WlBuffer,
    frame: Frame,
    /// Waits until the source was drawn again after this.
    after: Option<u64>,
}

enum Frame {
    Wlr(WlrFrame, bool),
    Own(OwnFrame),
    Ext(ExtFrame),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// There is nothing to show, for good.
    Gone,
    /// The buffer has another size or kind.
    Buffer,
    Other,
}

/// A program that gets one picture after the other.
pub(crate) struct Session {
    object: ExtSession,
    source: Source,
    pointer: bool,
    size: Size<i32, Physical>,
    /// The number of the last picture it got.
    seen: Option<u64>,
    buffer: Option<WlBuffer>,
    frame: Option<ExtFrame>,
}

/// What the compositor keeps for programs that look at the screen.
#[derive(Default)]
pub(crate) struct Captures {
    shots: Vec<Shot>,
    sessions: Vec<Session>,
    /// The last picture of each monitor or window that a program took.
    seen: Vec<(ClientId, Source, u64)>,
    /// While a picture is made: whether the pointer is in it.
    pub(crate) making: Option<bool>,
}

pub(crate) struct Asked {
    source: Source,
    area: Option<Pixels>,
    pointer: bool,
    used: AtomicBool,
}

pub(crate) fn offer(dh: &DisplayHandle) {
    dh.create_global::<State, WlrManager, _>(3, Trusted);
    dh.create_global::<State, OwnManager, _>(2, Trusted);
    dh.create_global::<State, OutputSources, _>(1, Trusted);
    dh.create_global::<State, WindowSources, _>(1, Trusted);
    dh.create_global::<State, ExtManager, _>(1, Trusted);
    dh.create_global::<State, SpaceSources, _>(1, Trusted);
}
crate::offer_trusted!(SpaceSources, |_, _, _| {});
crate::offer_trusted!(WlrManager, |_, _, _| {});
crate::offer_trusted!(OwnManager, |_, _, _| {});
crate::offer_trusted!(OutputSources, |_, _, _| {});
crate::offer_trusted!(WindowSources, |_, _, _| {});
crate::offer_trusted!(ExtManager, |_, _, _| {});

fn source_of(output: &wl_output::WlOutput) -> Source {
    Output::from_resource(output).map_or(Source::Nothing, |output| Source::Screen(output.name()))
}

/// The time a picture was made, as the protocols split it.
fn parts_of(time: std::time::Duration) -> (u32, u32, u32) {
    let secs = time.as_secs();
    ((secs >> 32) as u32, secs as u32, time.subsec_nanos())
}

/// The part of the picture in the buffer that shows `rect` of a monitor of `size` pixels.
fn area_of(
    rect: Rect,
    scale: f64,
    size: Size<i32, Physical>,
    transform: Transform,
) -> Option<Pixels> {
    let seen = transform.transform_size(size);
    let edge = |v: i32| (f64::from(v) * scale).round() as i32;
    let (x, y) = (edge(rect.x), edge(rect.y));
    let own = Rectangle::<i32, Physical>::new(
        (x, y).into(),
        (edge(rect.right()) - x, edge(rect.bottom()) - y).into(),
    );
    let own = own.intersection(Rectangle::from_size(seen))?;
    let own = transform.invert().transform_rect_in(own, &seen);
    let at = (own.loc.x, own.loc.y).into();
    (own.size.w > 0 && own.size.h > 0).then(|| Rectangle::new(at, (own.size.w, own.size.h).into()))
}

impl State {
    /// Its size as a buffer has it.
    fn source_size(&self, source: &Source) -> Option<Size<i32, Physical>> {
        match source {
            Source::Screen(name) => {
                let screen = &self.screens[self.screen(name)?];
                Some(screen.output.current_mode()?.size)
            }
            Source::Window(id) => {
                let (win, scale) = (self.desk.win(*id)?, self.scale_of(*id));
                let side = |v: i32| (f64::from(v) * scale).round().max(1.) as i32;
                Some((side(win.geo.w), side(win.geo.h)).into())
            }
            Source::Workspace(ws, _) => {
                let name = &self.desk.monitor_of(ws)?.name;
                let screen = &self.screens[self.screen(name)?];
                Some(screen.output.current_mode()?.size)
            }
            Source::Nothing => None,
        }
    }

    fn scale_of(&self, id: WinId) -> f64 {
        let monitor = self
            .desk
            .win(id)
            .and_then(|win| self.desk.monitor_of(&win.ws));
        let screen = monitor.and_then(|m| self.screen(&m.name));
        screen.map_or(1., |at| {
            self.screens[at].output.current_scale().fractional_scale()
        })
    }

    /// How often it was drawn.
    fn drawn(&self, source: &Source) -> u64 {
        match source {
            Source::Screen(name) => self.screen(name).map_or(0, |at| self.screens[at].frames),
            Source::Window(id) => self.windows.get(id).map_or(0, |shell| shell.commits),
            Source::Workspace(ws, _) => {
                let screen = self.desk.monitor_of(ws).and_then(|m| self.screen(&m.name));
                let frames = screen.map_or(0, |at| self.screens[at].frames);
                let commits = |w: &crate::desk::Win| self.windows.get(&w.id).map(|s| s.commits);
                let wins = self.desk.windows_of(ws).filter_map(commits);
                wins.fold(frames, u64::wrapping_add)
            }
            Source::Nothing => 0,
        }
    }

    /// Makes the pictures that programs wait for, if there is something new to see.
    pub(crate) fn take_shots(&mut self) {
        self.check_sessions();
        if self.captures.shots.is_empty() || !self.backend.is_active() {
            return;
        }
        let shots = std::mem::take(&mut self.captures.shots);
        for mut shot in shots {
            let alive = shot.buffer.is_alive()
                && match &shot.frame {
                    Frame::Wlr(frame, _) => frame.is_alive(),
                    Frame::Own(frame) => frame.is_alive(),
                    Frame::Ext(frame) => frame.is_alive(),
                };
            if !alive {
                continue;
            }
            let drawn = self.drawn(&shot.source);
            let gone = self.source_size(&shot.source).is_none();
            if !gone && shot.after.is_some_and(|after| after == drawn) {
                self.captures.shots.push(shot);
                continue;
            }
            let done = self.take_shot(&mut shot);
            if let Err(why) = done {
                tracing::debug!("no picture of {:?}: {why:?}", shot.source);
            }
            self.answer_shot(&shot, done, drawn);
        }
    }

    fn take_shot(&mut self, shot: &mut Shot) -> Result<(), Failure> {
        let size = self.source_size(&shot.source).ok_or(Failure::Gone)?;
        let whole = Rectangle::from_size((size.w, size.h).into());
        let area = shot.area.unwrap_or(whole);
        // The monitor may have changed since the area was fitted into it.
        if !whole.contains_rect(area) {
            return Err(Failure::Buffer);
        }
        self.captures.making = Some(shot.pointer);
        let made = self.parts_for(&shot.source);
        self.captures.making = None;
        let (parts, transform, clear) = made?;
        let mut tracker = OutputDamageTracker::new(size, 1., transform);
        let renderer = &mut self.gfx.renderer;
        let other = |problem: &dyn std::fmt::Display| {
            tracing::warn!("a picture could not be made: {problem}");
            Failure::Other
        };
        if let Ok(buffer) = get_dmabuf(&shot.buffer) {
            use smithay::backend::allocator::Buffer as _;
            let mut buffer = buffer.clone();
            if buffer.size() != area.size || area != whole {
                return Err(Failure::Buffer);
            }
            let mut target = renderer.bind(&mut buffer).map_err(|p| other(&p))?;
            let done = tracker.render_output(renderer, &mut target, 0, &parts, clear);
            let done = done.map_err(|p| other(&p))?;
            return done.sync.wait().map_err(|_| Failure::Other);
        }
        let facts = with_buffer_contents(&shot.buffer, |_, _, data| data);
        let facts = facts.map_err(|_| Failure::Buffer)?;
        let known = matches!(
            facts.format,
            wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888
        );
        if !known || (facts.width, facts.height) != (area.size.w, area.size.h) {
            return Err(Failure::Buffer);
        }
        let texture = renderer.create_buffer(Fourcc::Argb8888, whole.size);
        let mut texture: GlesTexture = texture.map_err(|p| other(&p))?;
        let mut target = renderer.bind(&mut texture).map_err(|p| other(&p))?;
        let done = tracker.render_output(renderer, &mut target, 0, &parts, clear);
        done.map_err(|p| other(&p))?;
        let copied = renderer.copy_framebuffer(&target, area, Fourcc::Argb8888);
        let copied = copied.map_err(|p| other(&p))?;
        let pixels = renderer.map_texture(&copied).map_err(|p| other(&p))?;
        let row = area.size.w as usize * 4;
        with_buffer_contents_mut(&shot.buffer, |to, len, data| {
            let (offset, stride) = (data.offset.max(0) as usize, data.stride.max(0) as usize);
            for (number, line) in pixels.chunks_exact(row).enumerate() {
                let at = offset + number * stride;
                if at + row > len {
                    return Err(Failure::Buffer);
                }
                // SAFETY: the row lies in the `len` bytes at `to`, which are not `pixels`.
                unsafe { to.add(at).copy_from_nonoverlapping(line.as_ptr(), row) };
            }
            Ok(())
        })
        .map_err(|_| Failure::Buffer)?
    }

    fn parts_for(&mut self, source: &Source) -> Result<(Vec<Part>, Transform, [f32; 4]), Failure> {
        match source {
            Source::Screen(name) => {
                let at = self.screen(name).ok_or(Failure::Gone)?;
                let mirror = self.screens[at].mirror.clone();
                let from = self.screen(&mirror).unwrap_or(at);
                let (mut parts, wall) = self.frame(from, &mut None);
                self.prepare_glass(from, &mut parts, wall);
                settle_frost(&mut parts);
                let clear = self.background();
                Ok((parts, self.screens[at].output.current_transform(), clear))
            }
            Source::Window(id) => {
                if self.lock.on || self.is_private(*id) {
                    return Err(Failure::Other);
                }
                let parts = self.content_parts(*id, self.scale_of(*id));
                Ok((parts, Transform::Normal, [0.; 4]))
            }
            Source::Workspace(ws, all) => {
                if self.lock.on {
                    return Err(Failure::Other);
                }
                let frame = self.workspace_frame(ws, *all);
                let (at, mut parts, wall) = frame.ok_or(Failure::Gone)?;
                self.prepare_glass(at, &mut parts, wall);
                settle_frost(&mut parts);
                let clear = if *all { self.background() } else { [0.; 4] };
                Ok((parts, self.screens[at].output.current_transform(), clear))
            }
            Source::Nothing => Err(Failure::Gone),
        }
    }

    fn answer_shot(&mut self, shot: &Shot, done: Result<(), Failure>, drawn: u64) {
        let (hi, lo, nanos) = parts_of(self.now());
        let size = self.source_size(&shot.source).unwrap_or_default();
        let size = shot
            .area
            .map_or((size.w, size.h), |area| (area.size.w, area.size.h));
        let remember = |captures: &mut Captures, client: Option<ClientId>| {
            captures
                .seen
                .retain(|(id, source, _)| Some(id) != client.as_ref() || *source != shot.source);
            // Programs come and go, and only a few record at a time.
            captures.seen.truncate(MOST_SEEN);
            let own = client.map(|id| (id, shot.source.clone(), drawn));
            captures.seen.splice(0..0, own);
        };
        match (&shot.frame, done) {
            (Frame::Wlr(frame, damage), Ok(())) => {
                if *damage {
                    remember(&mut self.captures, frame.client().map(|c| c.id()));
                }
                frame.flags(wlr_frame::Flags::empty());
                if *damage {
                    frame.damage(0, 0, size.0 as u32, size.1 as u32);
                }
                frame.ready(hi, lo, nanos);
            }
            (Frame::Wlr(frame, _), Err(_)) => frame.failed(),
            (Frame::Own(frame), Ok(())) => {
                remember(&mut self.captures, frame.client().map(|c| c.id()));
                frame.flags(own_frame::Flags::empty());
                frame.damage(0, 0, size.0 as u32, size.1 as u32);
                frame.ready(hi, lo, nanos);
            }
            (Frame::Own(frame), Err(_)) => frame.failed(),
            (Frame::Ext(frame), Ok(())) => {
                let sessions = &mut self.captures.sessions;
                if let Some(own) = sessions
                    .iter_mut()
                    .find(|s| s.frame.as_ref() == Some(frame))
                {
                    own.seen = Some(drawn);
                }
                let transform = match &shot.source {
                    Source::Screen(name) => self.screen(name).map(|at| &self.screens[at].output),
                    Source::Workspace(ws, _) => {
                        let screen = self.desk.monitor_of(ws).and_then(|m| self.screen(&m.name));
                        screen.map(|at| &self.screens[at].output)
                    }
                    _ => None,
                };
                let transform = transform.map(Output::current_transform).unwrap_or_default();
                frame.transform(transform.into());
                frame.damage(0, 0, size.0, size.1);
                frame.presentation_time(hi, lo, nanos);
                frame.ready();
            }
            (Frame::Ext(frame), Err(why)) => frame.failed(match why {
                Failure::Gone => FailureReason::Stopped,
                Failure::Buffer => FailureReason::BufferConstraints,
                Failure::Other => FailureReason::Unknown,
            }),
        }
        // Programs draw on when they hear that a picture was shown, also if nobody else sees them.
        let wins = match &shot.source {
            Source::Window(id) => vec![*id],
            Source::Workspace(ws, _) => self.desk.windows_of(ws).map(|w| w.id).collect(),
            _ => Vec::new(),
        };
        if done.is_ok() {
            for id in wins {
                self.keep_drawing(id);
            }
        }
    }

    /// Tells programs that record when what they record got another size or is gone.
    fn check_sessions(&mut self) {
        for at in (0..self.captures.sessions.len()).rev() {
            let session = &self.captures.sessions[at];
            let object = session.object.clone();
            match self.source_size(&session.source) {
                Some(size) if size != session.size => {
                    self.captures.sessions[at].size = size;
                    object.buffer_size(size.w as u32, size.h as u32);
                    object.done();
                }
                Some(_) => {}
                None => {
                    self.captures.sessions.remove(at);
                    object.stopped();
                    self.tell_sharing();
                }
            }
        }
    }

    fn tell_sharing(&mut self) {
        let on = !self.captures.sessions.is_empty();
        self.ipc.event("screencast", if on { "1,0" } else { "0,0" });
        self.emit_plain("screenshare.state", &[on.into()]);
    }

    fn last_seen(&self, client: Option<ClientId>, source: &Source) -> Option<u64> {
        let seen = &self.captures.seen;
        let own = seen
            .iter()
            .find(|(id, of, _)| Some(id) == client.as_ref() && of == source);
        own.map(|(_, _, number)| *number)
    }

    /// Tells what buffer a picture needs, for the two protocols that ask for one at a time.
    fn wanted_buffer(&self, asked: &Asked) -> Option<(u32, u32)> {
        let size = self.source_size(&asked.source)?;
        let size = asked
            .area
            .map_or((size.w, size.h), |area| (area.size.w, area.size.h));
        Some((size.0 as u32, size.1 as u32))
    }

    fn start_capture(&mut self, object: ExtSession, source: Source, pointer: bool) {
        let Some(size) = self.source_size(&source) else {
            object.stopped();
            return;
        };
        object.buffer_size(size.w as u32, size.h as u32);
        object.shm_format(wl_shm::Format::Xrgb8888);
        object.shm_format(wl_shm::Format::Argb8888);
        if let Some(node) = self.gfx.node {
            let formats = Bind::<smithay::backend::allocator::dmabuf::Dmabuf>::supported_formats(
                &self.gfx.renderer,
            );
            object.dmabuf_device(node.dev_id().to_ne_bytes().to_vec());
            for code in [Fourcc::Xrgb8888, Fourcc::Argb8888] {
                let own = formats
                    .iter()
                    .flat_map(|all| all.iter())
                    .filter(|f| f.code == code);
                let modifiers: Vec<u8> = own
                    .flat_map(|f| u64::from(f.modifier).to_ne_bytes())
                    .collect();
                if !modifiers.is_empty() {
                    object.dmabuf_format(code as u32, modifiers);
                }
            }
        }
        object.done();
        self.captures.sessions.push(Session {
            object,
            source,
            pointer,
            size,
            seen: None,
            buffer: None,
            frame: None,
        });
        self.tell_sharing();
    }
}

crate::answer!(WlrManager, (), |state, _, request, (), init| {
    let (frame, pointer, output, rect) = match request {
        wlr_manager::Request::CaptureOutput {
            frame,
            overlay_cursor,
            output,
        } => (frame, overlay_cursor, output, None),
        wlr_manager::Request::CaptureOutputRegion {
            frame,
            overlay_cursor,
            output,
            x,
            y,
            width,
            height,
        } => (
            frame,
            overlay_cursor,
            output,
            Some(Rect::new(x, y, width, height)),
        ),
        _ => return,
    };
    let mut source = source_of(&output);
    let mut area = None;
    if let (Some(rect), Some(output)) = (rect, Output::from_resource(&output)) {
        let scale = output.current_scale().fractional_scale();
        let size = output
            .current_mode()
            .map(|mode| mode.size)
            .unwrap_or_default();
        area = area_of(rect, scale, size, output.current_transform());
        if area.is_none() {
            source = Source::Nothing;
        }
    }
    let whole = area.is_none();
    let asked = Asked {
        source,
        area,
        pointer: pointer != 0,
        used: AtomicBool::new(false),
    };
    let size = state.wanted_buffer(&asked);
    let frame = init.init(frame, asked);
    let Some((w, h)) = size else {
        frame.failed();
        return;
    };
    frame.buffer(wl_shm::Format::Xrgb8888, w, h, w * 4);
    if frame.version() >= 3 {
        if whole && state.gfx.node.is_some() {
            frame.linux_dmabuf(Fourcc::Xrgb8888 as u32, w, h);
        }
        frame.buffer_done();
    }
});

crate::answer!(WlrFrame, Asked, |state, frame, request, asked, _| {
    let (buffer, damage) = match request {
        wlr_frame::Request::Copy { buffer } => (buffer, false),
        wlr_frame::Request::CopyWithDamage { buffer } => (buffer, true),
        _ => return,
    };
    if asked.used.swap(true, Ordering::Relaxed) {
        frame.post_error(wlr_frame::Error::AlreadyUsed, "the frame was used before");
        return;
    }
    let seen = state.last_seen(frame.client().map(|c| c.id()), &asked.source);
    state.captures.shots.push(Shot {
        source: asked.source.clone(),
        area: asked.area,
        pointer: asked.pointer,
        buffer,
        frame: Frame::Wlr(frame.clone(), damage),
        after: seen.filter(|_| damage),
    });
});

crate::answer!(OwnManager, (), |state, _, request, (), init| {
    let (frame, pointer, id) = match request {
        own_manager::Request::CaptureToplevel {
            frame,
            overlay_cursor,
            handle,
        } => {
            // Only half of the address fits in it.
            let found = state.windows.keys().find(|id| **id as u32 == handle);
            (frame, overlay_cursor, found.copied())
        }
        own_manager::Request::CaptureToplevelWithWlrToplevelHandle {
            frame,
            overlay_cursor,
            handle,
        } => (frame, overlay_cursor, crate::lists::window_of(&handle)),
        _ => return,
    };
    let source = id.map_or(Source::Nothing, Source::Window);
    let asked = Asked {
        source,
        area: None,
        pointer: pointer != 0,
        used: AtomicBool::new(false),
    };
    let size = state.wanted_buffer(&asked);
    let frame = init.init(frame, asked);
    let Some((w, h)) = size else {
        frame.failed();
        return;
    };
    frame.buffer(wl_shm::Format::Argb8888, w, h, w * 4);
    if state.gfx.node.is_some() {
        frame.linux_dmabuf(Fourcc::Argb8888 as u32, w, h);
    }
    frame.buffer_done();
});

crate::answer!(OwnFrame, Asked, |state, frame, request, asked, _| {
    let own_frame::Request::Copy {
        buffer,
        ignore_damage,
    } = request
    else {
        return;
    };
    if asked.used.swap(true, Ordering::Relaxed) {
        frame.post_error(own_frame::Error::AlreadyUsed, "the frame was used before");
        return;
    }
    let seen = state.last_seen(frame.client().map(|c| c.id()), &asked.source);
    state.captures.shots.push(Shot {
        source: asked.source.clone(),
        area: None,
        pointer: asked.pointer,
        buffer,
        frame: Frame::Own(frame.clone()),
        after: seen.filter(|_| ignore_damage == 0),
    });
});

crate::answer!(OutputSources, (), |_, _, request, (), init| {
    if let output_sources::Request::CreateSource { source, output } = request {
        init.init(source, source_of(&output));
    }
});

crate::answer!(WindowSources, (), |state, _, request, (), init| {
    if let window_sources::Request::CreateSource {
        source,
        toplevel_handle,
    } = request
    {
        let id = state.listed_window(&toplevel_handle);
        init.init(source, id.map_or(Source::Nothing, Source::Window));
    }
});

crate::answer!(SpaceSources, (), |_, manager, request, (), init| {
    if let space_sources::Request::CreateSource {
        source,
        workspace,
        mode,
    } = request
    {
        let ws = crate::lists::listed_workspace(&workspace);
        let all = match mode {
            WEnum::Value(mode) => mode == CaptureMode::Everything,
            WEnum::Unknown(_) => {
                let wrong = space_sources::Error::InvalidMode;
                manager.post_error(wrong, "there is no such way to capture");
                false
            }
        };
        let source_of = |ws| Source::Workspace(ws, all);
        init.init(source, ws.map_or(Source::Nothing, source_of));
    }
});

crate::answer!(ImageSource, Source, |_, _, _, _, _| {});

crate::answer!(
    ExtManager,
    (),
    |state, _, request, (), init| match request {
        ext_manager::Request::CreateSession {
            session,
            source,
            options,
        } => {
            let pointer = matches!(options, WEnum::Value(o) if o.contains(Options::PaintCursors));
            let session = init.init(session, ());
            let source = source.data::<Source>().cloned().unwrap_or(Source::Nothing);
            state.start_capture(session, source, pointer);
        }
        ext_manager::Request::CreatePointerCursorSession { session, .. } => {
            init.init(session, ());
        }
        _ => {}
    }
);

crate::answer!(CursorSession, (), |_, _, request, (), init| {
    if let cursor_session::Request::GetCaptureSession { session } = request {
        // The pointer is only shown as a part of the picture.
        init.init(session, ()).stopped();
    }
});

crate::answer!(
    ExtSession,
    (),
    |state, object, request, (), init| {
        if let ext_session::Request::CreateFrame { frame } = request {
            let frame = init.init(frame, object.clone());
            let sessions = &mut state.captures.sessions;
            let Some(own) = sessions.iter_mut().find(|s| s.object == *object) else {
                frame.failed(FailureReason::Stopped);
                return;
            };
            if own.frame.as_ref().is_some_and(Resource::is_alive) {
                object.post_error(
                    ext_session::Error::DuplicateFrame,
                    "there is a frame already",
                );
                return;
            }
            own.frame = Some(frame);
            own.buffer = None;
        }
    },
    |state, object, ()| {
        let before = state.captures.sessions.len();
        state.captures.sessions.retain(|s| s.object != *object);
        if before != state.captures.sessions.len() {
            state.tell_sharing();
        }
    }
);

crate::answer!(ExtFrame, ExtSession, |state, frame, request, session, _| {
    let sessions = &mut state.captures.sessions;
    let own = sessions.iter_mut().find(|s| s.object == *session);
    match request {
        ext_frame::Request::AttachBuffer { buffer } => {
            if let Some(own) = own {
                own.buffer = Some(buffer);
            }
        }
        ext_frame::Request::Capture => {
            let Some(own) = own else {
                frame.failed(FailureReason::Stopped);
                return;
            };
            let Some(buffer) = own.buffer.take() else {
                frame.post_error(ext_frame::Error::NoBuffer, "there is no buffer");
                return;
            };
            let shot = Shot {
                source: own.source.clone(),
                area: None,
                pointer: own.pointer,
                buffer,
                frame: Frame::Ext(frame.clone()),
                after: own.seen,
            };
            state.captures.shots.push(shot);
        }
        _ => {}
    }
});

/// Kinds of handles that name a window.
impl State {
    pub(crate) fn listed_window(&self, handle: &ExtForeignToplevelHandleV1) -> Option<WinId> {
        use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
        let wanted = ForeignToplevelHandle::from_resource(handle)?.identifier();
        let own = self
            .windows
            .iter()
            .find(|(_, shell)| shell.listed.identifier() == wanted);
        own.map(|(id, _)| *id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_a_turned_monitor_is_found_in_its_buffer() {
        let size = (1920, 1080).into();
        let part = |rect: Rect, scale, transform| {
            let area = area_of(rect, scale, size, transform)?;
            Some((area.loc.x, area.loc.y, area.size.w, area.size.h))
        };
        let rect = Rect::new(10, 20, 100, 50);
        assert_eq!(part(rect, 1., Transform::Normal), Some((10, 20, 100, 50)));
        assert_eq!(part(rect, 1.5, Transform::Normal), Some((15, 30, 150, 75)));
        // Its top left corner is another one, and its width is the height.
        let turned = part(rect, 1., Transform::_90).expect("a part");
        assert_eq!((turned.2, turned.3), (50, 100));
        assert_eq!(
            part(Rect::new(1900, 0, 100, 10), 1., Transform::Normal),
            Some((1900, 0, 20, 10))
        );
        assert_eq!(
            part(Rect::new(2000, 0, 10, 10), 1., Transform::Normal),
            None
        );
    }
}

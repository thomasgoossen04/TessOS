//! Where pictures go and input comes from: the monitors of the graphics cards, or screens that
//! exist only in memory.

use std::path::{Path, PathBuf};
use std::time::Duration;

use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::drm::compositor::{FrameError, FrameFlags};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements};
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, DrmEventTime as Time, NodeType, VrrSupport};
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::damage::{Error as DamageError, OutputDamageTracker};
use smithay::backend::renderer::element::RenderElementStates;
use smithay::backend::renderer::gles::{Capability, GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Bind, ImportDma, Offscreen};
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{UdevBackend, UdevEvent, primary_gpu};
use smithay::input::keyboard::LedState;
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{LoopHandle, RegistrationToken};
use smithay::reexports::drm::control::{
    Device as _, Mode as DrmMode, ModeTypeFlags, connector, crtc,
};
use smithay::reexports::input::{Device, DeviceCapability, Led, Libinput};
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags;
use smithay::utils::{DeviceFd, Physical, Size};
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder};
use smithay::wayland::drm_lease::{
    DrmLease, DrmLeaseBuilder, DrmLeaseHandler, DrmLeaseRequest, DrmLeaseState, LeaseRejected,
};

use crate::render::{Gfx, Part, Shown};
use crate::state::State;
use crate::timing::Timing;

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;
type Manager = DrmOutputManager<Allocator, Exporter, Shown, DrmDeviceFd>;
type Pipe = DrmOutput<Allocator, Exporter, Shown, DrmDeviceFd>;
type Problem = Box<dyn std::error::Error>;

/// A size in pixels and pictures in a thousand seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode {
    pub(crate) w: i32,
    pub(crate) h: i32,
    pub(crate) rate: i32,
    pub(crate) preferred: bool,
}

/// Something pictures can be sent to.
#[derive(Debug, Clone, Default)]
pub(crate) struct Head {
    pub(crate) name: String,
    pub(crate) make: String,
    pub(crate) model: String,
    pub(crate) serial: String,
    /// Millimeters.
    pub(crate) physical: (i32, i32),
    pub(crate) modes: Vec<Mode>,
    pub(crate) vrr: bool,
}

impl Head {
    pub(crate) fn description(&self) -> String {
        let parts = [&self.make, &self.model, &self.serial];
        let parts: Vec<&str> = parts
            .iter()
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();
        parts.join(" ")
    }
}

pub(crate) struct Rendered {
    /// Whether the picture is the same as before.
    pub(crate) empty: bool,
    pub(crate) states: RenderElementStates,
}

/// A screen in memory.
struct Virtual {
    head: Head,
    texture: Option<(GlesTexture, OutputDamageTracker)>,
    sequence: u64,
}

struct Monitor {
    head: Head,
    connector: connector::Handle,
    modes: Vec<DrmMode>,
    /// One it doesn't list, and whether it refused it.
    made: Option<(Timing, bool)>,
    pipe: Option<Pipe>,
}

struct Card {
    node: DrmNode,
    manager: Manager,
    monitors: Vec<Monitor>,
    /// What is plugged in that isn't for a desktop, with its name and description.
    headsets: Vec<(connector::Handle, String, String)>,
    token: RegistrationToken,
}

/// The headsets of a card that programs may take for themselves. It stays when the card goes, for
/// the programs that still talk about it.
struct Leasing {
    node: DrmNode,
    state: DrmLeaseState,
    offered: Vec<connector::Handle>,
    leases: Vec<DrmLease>,
}

struct Hardware {
    session: LibSeatSession,
    libinput: Libinput,
    /// The card that draws for all.
    gbm: GbmDevice<DrmDeviceFd>,
    primary: DrmNode,
    cards: Vec<Card>,
    leasing: Vec<Leasing>,
    keyboards: Vec<Device>,
    pointers: Vec<Device>,
}

#[derive(Default)]
pub(crate) struct Backend {
    virtuals: Vec<Virtual>,
    hardware: Option<Hardware>,
    made: u32,
}

/// What has to be watched once there is a compositor.
pub(crate) struct Sources {
    session: smithay::backend::session::libseat::LibSeatSessionNotifier,
    udev: UdevBackend,
    path: PathBuf,
    fd: DrmDeviceFd,
}

fn renderer(gbm: GbmDevice<DrmDeviceFd>) -> Result<GlesRenderer, Problem> {
    // SAFETY: the device lives as long as the display, which holds it.
    let display = unsafe { EGLDisplay::new(gbm)? };
    let context = EGLContext::new(&display)?;
    // SAFETY: the context is new, and only this renderer uses it.
    let able = unsafe { GlesRenderer::supported_capabilities(&context)? };
    // A fence after every texture is for several contexts that share them. There is one here, and
    // each fence sends what was drawn so far to the graphics card.
    let used = able.into_iter().filter(|c| *c != Capability::Fencing);
    // SAFETY: as above.
    Ok(unsafe { GlesRenderer::with_capabilities(context, used)? })
}

fn open(session: &mut LibSeatSession, path: &Path) -> Result<DrmDeviceFd, Problem> {
    let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK;
    Ok(DrmDeviceFd::new(DeviceFd::from(session.open(path, flags)?)))
}

/// The cards to use, the one that draws first. `AQ_DRM_DEVICES` names them for Hyprland too.
fn cards(udev: &UdevBackend, seat: &str) -> Vec<PathBuf> {
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.into());
    if let Some(chosen) = std::env::var_os("AQ_DRM_DEVICES") {
        let chosen: Vec<PathBuf> = std::env::split_paths(&chosen).map(|p| real(&p)).collect();
        if chosen.iter().any(|path| path.exists()) {
            return chosen;
        }
    }
    let mut all: Vec<PathBuf> = udev.device_list().map(|(_, path)| path.into()).collect();
    if let Some(first) = primary_gpu(seat).ok().flatten()
        && let Some(at) = all.iter().position(|path| real(path) == real(&first))
    {
        all.swap(0, at);
    }
    all
}

impl Backend {
    /// The backend of a test: it draws on a graphics card, but on no monitor.
    pub(crate) fn headless() -> Result<(Backend, Gfx), Problem> {
        let wanted = std::env::var_os("TESS_COMPOSITOR_RENDER_NODE").map(PathBuf::from);
        let nodes = (128..136).map(|n| PathBuf::from(format!("/dev/dri/renderD{n}")));
        let nodes: Vec<PathBuf> = match wanted {
            Some(path) => vec![path],
            None => nodes.filter(|path| path.exists()).collect(),
        };
        let mut last: Problem = "there is no graphics card to draw with".into();
        for path in nodes {
            let made = (|| {
                let file = std::fs::File::options()
                    .read(true)
                    .write(true)
                    .open(&path)?;
                let fd = DrmDeviceFd::new(DeviceFd::from(std::os::fd::OwnedFd::from(file)));
                let node = DrmNode::from_file(&fd)?;
                let gfx = Gfx::new(renderer(GbmDevice::new(fd)?)?, Some(node))?;
                Ok::<_, Problem>(gfx)
            })();
            match made {
                Ok(gfx) => return Ok((Backend::default(), gfx)),
                Err(problem) => last = problem,
            }
        }
        Err(last)
    }

    pub(crate) fn hardware() -> Result<(Backend, Gfx, Sources), Problem> {
        let (mut session, notifier) = LibSeatSession::new()?;
        let seat = session.seat();
        let udev = UdevBackend::new(&seat)?;
        let mut last: Problem = "there is no graphics card".into();
        for path in cards(&udev, &seat) {
            let made = (|| {
                let fd = open(&mut session, &path)?;
                let gbm = GbmDevice::new(fd.clone())?;
                let node = DrmNode::from_file(&fd)?;
                let render = node.node_with_type(NodeType::Render).and_then(Result::ok);
                let gfx = Gfx::new(renderer(gbm.clone())?, Some(render.unwrap_or(node)))?;
                Ok::<_, Problem>((fd, gbm, node, gfx))
            })();
            let (fd, gbm, primary, gfx) = match made {
                Ok(made) => made,
                Err(problem) => {
                    tracing::warn!("{} can't draw: {problem}", path.display());
                    last = problem;
                    continue;
                }
            };
            let interface = LibinputSessionInterface::from(session.clone());
            let mut libinput = Libinput::new_with_udev(interface);
            if libinput.udev_assign_seat(&seat).is_err() {
                return Err("the mouse and the keyboard can't be read".into());
            }
            let hardware = Hardware {
                session,
                libinput,
                gbm,
                primary,
                cards: Vec::new(),
                leasing: Vec::new(),
                keyboards: Vec::new(),
                pointers: Vec::new(),
            };
            let backend = Backend {
                hardware: Some(hardware),
                ..Backend::default()
            };
            let sources = Sources {
                session: notifier,
                udev,
                path,
                fd,
            };
            return Ok((backend, gfx, sources));
        }
        Err(last)
    }

    /// Whether the session is on the screen, and not another one.
    pub(crate) fn is_active(&self) -> bool {
        self.hardware.as_ref().is_none_or(|h| h.session.is_active())
    }

    pub(crate) fn is_headless(&self) -> bool {
        self.hardware.is_none()
    }

    /// The device that explicit synchronization goes through.
    pub(crate) fn sync_device(&self) -> Option<DrmDeviceFd> {
        let card = self.hardware.as_ref()?;
        let card = card.cards.iter().find(|c| c.node == card.primary)?;
        Some(card.manager.device().device_fd().clone())
    }

    pub(crate) fn heads(&self) -> Vec<Head> {
        let cards = self.hardware.iter().flat_map(|h| &h.cards);
        let real = cards.flat_map(|card| card.monitors.iter().map(|m| m.head.clone()));
        real.chain(self.virtuals.iter().map(|v| v.head.clone()))
            .collect()
    }

    pub(crate) fn set_leds(&mut self, leds: LedState) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        let mut on = Led::empty();
        on.set(Led::CAPSLOCK, leds.caps == Some(true));
        on.set(Led::NUMLOCK, leds.num == Some(true));
        on.set(Led::SCROLLLOCK, leds.scroll == Some(true));
        for keyboard in &mut hardware.keyboards {
            keyboard.led_update(on);
        }
    }

    pub(crate) fn add_device(&mut self, device: Device) {
        if let Some(hardware) = &mut self.hardware {
            if device.has_capability(DeviceCapability::Keyboard) {
                hardware.keyboards.push(device.clone());
            }
            hardware.pointers.push(device);
        }
    }

    pub(crate) fn remove_device(&mut self, device: &Device) {
        if let Some(hardware) = &mut self.hardware {
            hardware.keyboards.retain(|other| other != device);
            hardware.pointers.retain(|other| other != device);
        }
    }

    /// Every device of the mouse, the keyboard and so on.
    pub(crate) fn devices(&self) -> Vec<Device> {
        self.hardware
            .as_ref()
            .map(|h| h.pointers.clone())
            .unwrap_or_default()
    }

    pub(crate) fn change_vt(&mut self, vt: i32) {
        if let Some(hardware) = &mut self.hardware
            && let Err(problem) = hardware.session.change_vt(vt)
        {
            tracing::warn!("terminal {vt} can't be shown: {problem}");
        }
    }

    /// Adds a screen that exists only in memory, and returns its name.
    pub(crate) fn add_virtual(&mut self, name: Option<&str>, size: (i32, i32)) -> String {
        self.made += 1;
        let name = name.map_or_else(|| format!("HEADLESS-{}", self.made), Into::into);
        self.virtuals.push(Virtual {
            head: Head {
                name: name.clone(),
                make: "TessOS".into(),
                model: "headless".into(),
                modes: vec![Mode {
                    w: size.0,
                    h: size.1,
                    rate: 60_000,
                    preferred: true,
                }],
                ..Head::default()
            },
            texture: None,
            sequence: 0,
        });
        name
    }

    pub(crate) fn remove_virtual(&mut self, name: &str) -> bool {
        let before = self.virtuals.len();
        self.virtuals.retain(|v| v.head.name != name);
        before != self.virtuals.len()
    }

    /// Whether a screen exists only in memory.
    pub(crate) fn picture_only(&self, name: &str) -> bool {
        self.virtuals.iter().any(|v| v.head.name == name)
    }

    /// The picture of a screen in memory.
    #[cfg(test)]
    pub(crate) fn picture(&self, name: &str) -> Option<GlesTexture> {
        let found = self.virtuals.iter().find(|v| v.head.name == name)?;
        found.texture.as_ref().map(|(texture, _)| texture.clone())
    }

    fn monitor(&mut self, name: &str) -> Option<&mut Monitor> {
        let cards = &mut self.hardware.as_mut()?.cards;
        cards
            .iter_mut()
            .flat_map(|card| &mut card.monitors)
            .find(|m| m.head.name == name)
    }

    /// Lets a monitor be started in a mode it doesn't list. `None` if it refused that before.
    pub(crate) fn make_mode(&mut self, name: &str, timing: Timing) -> Option<Mode> {
        let monitor = self.monitor(name)?;
        if monitor.made == Some((timing, true)) {
            return None;
        }
        monitor.made = Some((timing, false));
        let made = DrmMode::from(timing.raw());
        if !monitor.modes.contains(&made) {
            monitor.modes.push(made);
        }
        let own = smithay::output::Mode::from(made);
        Some(Mode {
            w: own.size.w,
            h: own.size.h,
            rate: own.refresh,
            preferred: false,
        })
    }

    /// Doesn't try the made mode of a monitor again. Whether it had one that wasn't refused.
    pub(crate) fn refuse_made(&mut self, name: &str) -> bool {
        let made = self.monitor(name).and_then(|m| m.made.as_mut());
        let refused = made.is_some_and(|(_, refused)| !std::mem::replace(refused, true));
        if let Some(pipe) = self
            .monitor(name)
            .and_then(|m| m.pipe.as_mut())
            .filter(|_| refused)
        {
            // What is left of the attempt must not come back with the next mode.
            let _ = pipe.with_compositor(|c| c.reset_state());
        }
        refused
    }

    /// Starts a monitor in the mode `output` has, or changes to that.
    pub(crate) fn enable(
        &mut self,
        name: &str,
        output: &Output,
        gfx: &mut Gfx,
        ten_bit: bool,
        vrr: bool,
    ) -> Result<(), Problem> {
        let mode = output.current_mode().ok_or("it has no mode")?;
        if let Some(screen) = self.virtuals.iter_mut().find(|v| v.head.name == name) {
            let size = (mode.size.w, mode.size.h).into();
            let texture = gfx.renderer.create_buffer(Fourcc::Abgr8888, size)?;
            let tracker = OutputDamageTracker::from_output(output);
            screen.texture = Some((texture, tracker));
            return Ok(());
        }
        let hardware = self.hardware.as_mut().ok_or("it is gone")?;
        let is_here = |card: &Card| card.monitors.iter().any(|m| m.head.name == name);
        let node = hardware.cards.iter().find(|card| is_here(card));
        let node = node.ok_or("it is gone")?.node;
        let used = hardware.used_crtcs(node);
        let card = hardware.cards.iter_mut().find(|card| card.node == node);
        let card = card.ok_or("it is gone")?;
        let monitor = card.monitors.iter_mut().find(|m| m.head.name == name);
        let monitor = monitor.ok_or("it is gone")?;
        let wanted = |m: &&DrmMode| smithay::output::Mode::from(**m) == mode;
        let chosen = *monitor
            .modes
            .iter()
            .find(wanted)
            .ok_or("it lacks this mode")?;
        let none = DrmOutputRenderElements::<GlesRenderer, Part>::default();
        if let Some(pipe) = &mut monitor.pipe {
            if pipe.with_compositor(|c| c.pending_mode()) != chosen {
                pipe.use_mode(chosen, &mut gfx.renderer, &none)?;
            }
        } else {
            let crtc = free_crtc(card.manager.device(), monitor.connector, &used)?;
            let made = card.manager.initialize_output(
                crtc,
                chosen,
                &[monitor.connector],
                output,
                None,
                &mut gfx.renderer,
                &none,
            )?;
            monitor.pipe = Some(made);
        }
        let connector = monitor.connector;
        let allocator = card.manager.allocator().clone();
        let formats = gfx.renderer.egl_context().dmabuf_render_formats().clone();
        if let Some(pipe) = &mut monitor.pipe {
            let deep = [
                Fourcc::Xrgb2101010,
                Fourcc::Xbgr2101010,
                Fourcc::Argb2101010,
            ];
            if ten_bit && !deep.contains(&pipe.format()) {
                let mut found = false;
                for fourcc in deep {
                    let own = formats.iter().filter(|f| f.code == fourcc);
                    let own: Vec<Modifier> = own.map(|f| f.modifier).collect();
                    let set = |c: &mut _| set_format(c, allocator.clone(), fourcc, own);
                    if !found && pipe.with_compositor(set) {
                        found = true;
                    }
                }
                if !found {
                    tracing::warn!("{name} has no picture with 10 bits for a color");
                }
            }
            let supports = pipe.with_compositor(|c| c.vrr_supported(connector));
            let supports = supports.is_ok_and(|s| s != VrrSupport::NotSupported);
            monitor.head.vrr = supports;
            if supports {
                let _ = pipe.with_compositor(|c| c.use_vrr(vrr));
            }
        }
        Ok(())
    }

    pub(crate) fn set_vrr(&mut self, name: &str, on: bool) {
        if let Some(monitor) = self.monitor(name).filter(|m| m.head.vrr)
            && let Some(pipe) = &mut monitor.pipe
            && pipe.with_compositor(|c| c.vrr_enabled()) != on
            && let Err(problem) = pipe.with_compositor(|c| c.use_vrr(on))
        {
            tracing::warn!("{name} keeps its rate: {problem}");
        }
    }

    pub(crate) fn is_vrr(&self, name: &str) -> bool {
        let cards = self.hardware.iter().flat_map(|h| &h.cards);
        cards
            .flat_map(|card| &card.monitors)
            .find(|m| m.head.name == name)
            .and_then(|m| m.pipe.as_ref())
            .is_some_and(|pipe| pipe.with_compositor(|c| c.vrr_enabled()))
    }

    pub(crate) fn disable(&mut self, name: &str) {
        if let Some(screen) = self.virtuals.iter_mut().find(|v| v.head.name == name) {
            screen.texture = None;
        } else if let Some(monitor) = self.monitor(name)
            && let Some(pipe) = monitor.pipe.take()
        {
            let _ = pipe.with_compositor(|c| c.clear());
        }
    }

    /// Turns a monitor off to save power. The next picture turns it on.
    pub(crate) fn sleep(&mut self, name: &str) {
        if let Some(pipe) = self.monitor(name).and_then(|m| m.pipe.as_mut())
            && let Err(problem) = pipe.with_compositor(|c| c.clear())
        {
            tracing::warn!("{name} can't be turned off: {problem}");
        }
    }

    pub(crate) fn gamma_size(&mut self, name: &str) -> Option<usize> {
        let hardware = self.hardware.as_ref()?;
        let (card, crtc) = find_crtc(hardware, name)?;
        let info = card.manager.device().get_crtc(crtc).ok()?;
        Some(info.gamma_length() as usize).filter(|size| *size > 0)
    }

    pub(crate) fn set_gamma(&mut self, name: &str, ramps: [&[u16]; 3]) -> bool {
        let Some(hardware) = self.hardware.as_ref() else {
            return false;
        };
        let [r, g, b] = ramps;
        find_crtc(hardware, name)
            .is_some_and(|(card, crtc)| card.manager.device().set_gamma(crtc, r, g, b).is_ok())
    }

    pub(crate) fn render(
        &mut self,
        name: &str,
        gfx: &mut Gfx,
        parts: &[Part],
        clear: [f32; 4],
        scanout: bool,
    ) -> Result<Rendered, Problem> {
        if let Some(screen) = self.virtuals.iter_mut().find(|v| v.head.name == name) {
            let (texture, tracker) = screen.texture.as_mut().ok_or("it is off")?;
            let mut target = gfx.renderer.bind(texture)?;
            let done = tracker.render_output(&mut gfx.renderer, &mut target, 1, parts, clear);
            return match done {
                Ok(done) => Ok(Rendered {
                    empty: done.damage.is_none(),
                    states: done.states,
                }),
                Err(DamageError::OutputNoMode(problem)) => Err(problem.into()),
                Err(DamageError::Rendering(problem)) => Err(problem.into()),
            };
        }
        let pipe = self.monitor(name).and_then(|m| m.pipe.as_mut());
        let pipe = pipe.ok_or("it is gone")?;
        let mut flags = FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT;
        if scanout {
            flags |= FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT;
        }
        let done = pipe.render_frame(&mut gfx.renderer, parts, clear, flags)?;
        if done.needs_sync()
            && let smithay::backend::drm::compositor::PrimaryPlaneElement::Swapchain(element) =
                &done.primary_element
        {
            let _ = element.sync.wait();
        }
        Ok(Rendered {
            empty: done.is_empty,
            states: done.states,
        })
    }

    /// The buffers a monitor can show as they are, before those that have to be drawn.
    pub(crate) fn feedback(&self, name: &str, gfx: &Gfx) -> Option<DmabufFeedback> {
        let cards = &self.hardware.as_ref()?.cards;
        let (card, monitor) = cards.iter().find_map(|card| {
            let monitor = card.monitors.iter().find(|m| m.head.name == name)?;
            Some((card, monitor))
        })?;
        let screen = card.manager.device().device_fd().dev_id().ok()?;
        let known = gfx.renderer.dmabuf_formats();
        let pipe = monitor.pipe.as_ref()?;
        let direct: Vec<_> = pipe.with_compositor(|c| {
            let formats = &c.surface().plane_info().formats;
            formats
                .iter()
                .filter(|f| known.contains(f))
                .copied()
                .collect()
        });
        let made = DmabufFeedbackBuilder::new(gfx.node?.dev_id(), known)
            .add_preference_tranche(screen, Some(TrancheFlags::Scanout), direct)
            .build();
        made.ok()
    }

    /// Sends the picture that was drawn to the monitor.
    pub(crate) fn queue(
        &mut self,
        name: &str,
        shown: Shown,
        handle: &LoopHandle<'static, State>,
    ) -> Result<(), Problem> {
        if let Some(screen) = self.virtuals.iter_mut().find(|v| v.head.name == name) {
            screen.sequence += 1;
            let sequence = screen.sequence;
            let rate = screen.head.modes.first().map_or(60_000, |mode| mode.rate);
            let long = Duration::from_secs_f64(1000. / f64::from(rate));
            let (name, mut shown) = (name.to_owned(), Some(shown));
            let timer = Timer::from_duration(long);
            handle.insert_source(timer, move |_, (), state| {
                let now = state.now();
                state.presented(&name, shown.take(), now, sequence, Kind::empty());
                TimeoutAction::Drop
            })?;
            return Ok(());
        }
        let pipe = self.monitor(name).and_then(|m| m.pipe.as_mut());
        match pipe.ok_or("it is gone")?.queue_frame(shown) {
            Ok(()) | Err(FrameError::EmptyFrame) => Ok(()),
            Err(problem) => Err(problem.into()),
        }
    }
}

fn set_format(
    compositor: &mut smithay::backend::drm::compositor::DrmCompositor<
        Allocator,
        Exporter,
        Shown,
        DrmDeviceFd,
    >,
    allocator: Allocator,
    fourcc: Fourcc,
    modifiers: Vec<Modifier>,
) -> bool {
    compositor.set_format(allocator, fourcc, modifiers).is_ok()
}

impl Hardware {
    /// Tells programs which headsets there are, after anything that may have changed them.
    fn offer_headsets(&mut self) {
        for leasing in &mut self.leasing {
            let card = self.cards.iter().find(|card| card.node == leasing.node);
            let headsets = card.map_or(&[][..], |card| &card.headsets);
            let gone = |c: &connector::Handle| headsets.iter().all(|(other, ..)| other != c);
            for connector in leasing.offered.extract_if(.., |c| gone(c)) {
                leasing.state.withdraw_connector(connector);
            }
            for (connector, name, description) in headsets {
                if !leasing.offered.contains(connector) {
                    let (name, description) = (name.clone(), description.clone());
                    leasing
                        .state
                        .add_connector::<State>(*connector, name, description);
                    leasing.offered.push(*connector);
                }
            }
            if card.is_none() {
                leasing.leases.clear();
                leasing.state.disable_global::<State>();
            }
        }
    }

    /// The outputs of a card that monitors or headsets have.
    fn used_crtcs(&self, node: DrmNode) -> Vec<crtc::Handle> {
        let cards = self.cards.iter().filter(|card| card.node == node);
        let pipes = cards
            .flat_map(|card| &card.monitors)
            .filter_map(|m| m.pipe.as_ref());
        let leasing = self.leasing.iter().filter(|leasing| leasing.node == node);
        let leased = leasing
            .flat_map(|l| &l.leases)
            .flat_map(|lease| lease.crtcs().copied());
        pipes.map(|pipe| pipe.crtc()).chain(leased).collect()
    }
}

impl DrmLeaseHandler for State {
    fn drm_lease_state(&mut self, node: DrmNode) -> &mut DrmLeaseState {
        let hardware = self.backend.hardware.as_mut();
        let leasing = hardware.and_then(|h| h.leasing.iter_mut().find(|l| l.node == node));
        // Smithay asks only for a card that was offered, and those are kept.
        &mut leasing.expect("a card whose headsets were offered").state
    }

    fn lease_request(
        &mut self,
        node: DrmNode,
        request: DrmLeaseRequest,
    ) -> Result<DrmLeaseBuilder, LeaseRejected> {
        let hardware = self.backend.hardware.as_ref();
        let hardware = hardware.ok_or_else(LeaseRejected::default)?;
        let card = hardware.cards.iter().find(|card| card.node == node);
        let card = card.ok_or_else(LeaseRejected::default)?;
        let device = card.manager.device();
        let mut used = hardware.used_crtcs(node);
        let mut builder = DrmLeaseBuilder::new(device);
        for connector in request.connectors {
            if card.headsets.iter().all(|(own, ..)| *own != connector) {
                return Err(LeaseRejected::default());
            }
            let crtc = free_crtc(device, connector, &used).map_err(|_| LeaseRejected::default())?;
            used.push(crtc);
            builder.add_connector(connector);
            builder.add_crtc(crtc);
            let planes = device.planes(&crtc).map_err(LeaseRejected::with_cause)?;
            let claim = |plane: &smithay::backend::drm::PlaneInfo| {
                Some((plane.handle, device.claim_plane(plane.handle, crtc)?))
            };
            let (plane, claimed) = planes
                .primary
                .iter()
                .find_map(claim)
                .ok_or_else(LeaseRejected::default)?;
            builder.add_plane(plane, claimed);
            if let Some((plane, claimed)) = planes.cursor.iter().find_map(claim) {
                builder.add_plane(plane, claimed);
            }
        }
        Ok(builder)
    }

    fn new_active_lease(&mut self, node: DrmNode, lease: DrmLease) {
        let hardware = self.backend.hardware.as_mut();
        let leasing = hardware.and_then(|h| h.leasing.iter_mut().find(|l| l.node == node));
        if let Some(leasing) = leasing {
            leasing.leases.push(lease);
        }
    }

    fn lease_destroyed(&mut self, node: DrmNode, lease: u32) {
        let hardware = self.backend.hardware.as_mut();
        let leasing = hardware.and_then(|h| h.leasing.iter_mut().find(|l| l.node == node));
        if let Some(leasing) = leasing {
            leasing.leases.retain(|other| other.id() != lease);
        }
    }
}
smithay::delegate_drm_lease!(State);

fn find_crtc<'a>(hardware: &'a Hardware, name: &str) -> Option<(&'a Card, crtc::Handle)> {
    hardware.cards.iter().find_map(|card| {
        let monitor = card.monitors.iter().find(|m| m.head.name == name)?;
        Some((card, monitor.pipe.as_ref()?.crtc()))
    })
}

fn free_crtc(
    device: &DrmDevice,
    connector: connector::Handle,
    used: &[crtc::Handle],
) -> Result<crtc::Handle, Problem> {
    let resources = device.resource_handles()?;
    let info = device.get_connector(connector, false)?;
    // The one the monitor had before, so that the picture doesn't go away for a moment.
    let before = info
        .current_encoder()
        .and_then(|e| device.get_encoder(e).ok()?.crtc());
    let encoders = info
        .encoders()
        .iter()
        .filter_map(|e| device.get_encoder(*e).ok());
    let mut able: Vec<crtc::Handle> = encoders
        .flat_map(|encoder| resources.filter_crtcs(encoder.possible_crtcs()))
        .collect();
    able.sort_by_key(|crtc| Some(*crtc) != before);
    let free = able.into_iter().find(|crtc| !used.contains(crtc));
    free.ok_or_else(|| "the graphics card has no room for one more monitor".into())
}

/// The maker, the model and the serial number in the description a monitor sends.
fn read_edid(edid: &[u8]) -> Option<(String, String, String)> {
    let id = u16::from_be_bytes([*edid.get(8)?, *edid.get(9)?]);
    let letter = |shift: u16| char::from(b'@' + ((id >> shift) & 31) as u8);
    let code: String = [letter(10), letter(5), letter(0)].iter().collect();
    let list = std::fs::read_to_string("/usr/share/hwdata/pnp.ids").unwrap_or_default();
    let known = list
        .lines()
        .find_map(|line| line.strip_prefix(&code)?.strip_prefix('\t'));
    let make = known.map_or_else(|| code.clone(), |name| name.trim().to_owned());
    let (mut model, mut serial) = (String::new(), String::new());
    for block in edid.get(54..126)?.chunks(18) {
        let text = || {
            let text = String::from_utf8_lossy(&block[5..]);
            text.split('\n')
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        match block[..5] {
            [0, 0, 0, 0xfc, _] => model = text(),
            [0, 0, 0, 0xff, _] => serial = text(),
            _ => {}
        }
    }
    if model.is_empty() {
        model = format!("0x{:04X}", u16::from_le_bytes([edid[10], edid[11]]));
    }
    if serial.is_empty() {
        let number = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);
        serial = if number == 0 {
            String::new()
        } else {
            format!("0x{number:08X}")
        };
    }
    Some((make, model, serial))
}

fn property(device: &DrmDevice, connector: connector::Handle, wanted: &str) -> Option<u64> {
    let all = device.get_properties(connector).ok()?;
    let (ids, values) = all.as_props_and_values();
    ids.iter().zip(values).find_map(|(id, value)| {
        let info = device.get_property(*id).ok()?;
        (info.name().to_str() == Ok(wanted)).then_some(*value)
    })
}

/// Everything that is plugged in, with what was known of it before.
fn scan(card: &mut Card) {
    let device = card.manager.device();
    let Ok(resources) = device.resource_handles() else {
        return;
    };
    let mut found = Vec::new();
    let mut headsets = Vec::new();
    for connector in resources.connectors() {
        let Ok(info) = device.get_connector(*connector, true) else {
            continue;
        };
        if info.state() != connector::State::Connected || info.modes().is_empty() {
            continue;
        }
        let edid = property(device, *connector, "EDID");
        let edid = edid.and_then(|blob| device.get_property_blob(blob).ok());
        let (make, model, serial) = edid.and_then(|e| read_edid(&e)).unwrap_or_default();
        // Headsets are for the programs that know them.
        if property(device, *connector, "non-desktop") == Some(1) {
            let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
            headsets.push((*connector, name, format!("{make} {model}")));
            continue;
        }
        let vrr = property(device, *connector, "vrr_capable") == Some(1);
        let modes = info.modes().iter().map(|mode| {
            let own = smithay::output::Mode::from(*mode);
            Mode {
                w: own.size.w,
                h: own.size.h,
                rate: own.refresh,
                preferred: mode.mode_type().contains(ModeTypeFlags::PREFERRED),
            }
        });
        let physical = info.size().unwrap_or_default();
        let head = Head {
            name: format!("{}-{}", info.interface().as_str(), info.interface_id()),
            make,
            model,
            serial,
            physical: (physical.0 as i32, physical.1 as i32),
            modes: modes.collect(),
            vrr,
        };
        found.push((head, *connector, info.modes().to_vec()));
    }
    card.headsets = headsets;
    let mut before = std::mem::take(&mut card.monitors);
    for (head, connector, modes) in found {
        let old = before.iter().position(|m| m.connector == connector);
        let old = old.map(|at| before.swap_remove(at));
        // Another monitor on the same plug starts anew.
        let pipe = old.filter(|m| m.head.description() == head.description());
        card.monitors.push(Monitor {
            head,
            connector,
            modes,
            made: None,
            pipe: pipe.and_then(|m| m.pipe),
        });
    }
}

impl State {
    /// Adds the cards and what else there is, and watches for changes.
    pub(crate) fn watch_hardware(&mut self, sources: Sources) -> Result<(), Problem> {
        let Sources {
            session,
            udev,
            path,
            fd,
        } = sources;
        let Some(hardware) = &mut self.backend.hardware else {
            return Ok(());
        };
        let seat = hardware.session.seat();
        let others: Vec<PathBuf> = cards(&udev, &seat)
            .into_iter()
            .filter(|p| *p != path)
            .collect();
        let input = LibinputInputBackend::new(hardware.libinput.clone());
        self.add_card(fd)?;
        for path in others {
            self.open_card(&path);
        }
        self.handle
            .insert_source(input, |event, (), state| state.input(event))?;
        self.handle
            .insert_source(session, |event, (), state| match event {
                SessionEvent::PauseSession => state.pause(),
                SessionEvent::ActivateSession => state.resume(),
            })?;
        self.handle
            .insert_source(udev, |event, (), state| match event {
                UdevEvent::Added { path, .. } => {
                    let chosen = std::env::var_os("AQ_DRM_DEVICES").is_some();
                    if !chosen {
                        state.open_card(&path);
                        state.apply_monitors();
                    }
                }
                UdevEvent::Changed { device_id } => {
                    let hardware = state.backend.hardware.as_mut();
                    let cards = hardware.into_iter().flat_map(|h| &mut h.cards);
                    cards
                        .filter(|c| c.node.dev_id() == device_id)
                        .for_each(scan);
                    if let Some(hardware) = &mut state.backend.hardware {
                        hardware.offer_headsets();
                    }
                    state.apply_monitors();
                }
                UdevEvent::Removed { device_id } => {
                    if let Some(hardware) = &mut state.backend.hardware {
                        let found = hardware
                            .cards
                            .iter()
                            .position(|c| c.node.dev_id() == device_id);
                        if let Some(at) = found {
                            let card = hardware.cards.remove(at);
                            state.handle.remove(card.token);
                            hardware.offer_headsets();
                        }
                    }
                    state.apply_monitors();
                }
            })?;
        Ok(())
    }

    fn open_card(&mut self, path: &Path) {
        let Some(hardware) = &mut self.backend.hardware else {
            return;
        };
        let opened = open(&mut hardware.session, path);
        if let Err(problem) = opened.and_then(|fd| self.add_card(fd)) {
            tracing::warn!("{} is left out: {problem}", path.display());
        }
    }

    fn add_card(&mut self, fd: DrmDeviceFd) -> Result<(), Problem> {
        let hardware = self
            .backend
            .hardware
            .as_mut()
            .ok_or("there is no session")?;
        let node = DrmNode::from_file(&fd)?;
        if hardware.cards.iter().any(|card| card.node == node) {
            return Ok(());
        }
        let (device, events) = DrmDevice::new(fd.clone(), true)?;
        let gbm = GbmDevice::new(fd)?;
        let own = node == hardware.primary;
        let all = self.gfx.renderer.egl_context().dmabuf_render_formats();
        let formats: Vec<Format> = if own {
            all.iter().copied().collect()
        } else {
            // What every card can read.
            let plain = all.iter().filter(|f| f.modifier == Modifier::Linear);
            plain.copied().collect()
        };
        let mut flags = GbmBufferFlags::RENDERING;
        flags |= if own {
            GbmBufferFlags::SCANOUT
        } else {
            GbmBufferFlags::LINEAR
        };
        let allocator = GbmAllocator::new(hardware.gbm.clone(), flags);
        let exporter = GbmFramebufferExporter::new(gbm.clone(), own.then_some(node));
        let colors = [
            Fourcc::Xrgb8888,
            Fourcc::Xbgr8888,
            Fourcc::Argb8888,
            Fourcc::Abgr8888,
        ];
        let manager = Manager::new(device, allocator, exporter, Some(gbm), colors, formats);
        let token = self
            .handle
            .insert_source(events, move |event, info, state| match event {
                DrmEvent::VBlank(crtc) => {
                    let info = info.as_ref();
                    let time = info.and_then(|info| match info.time {
                        Time::Monotonic(time) => Some(time),
                        Time::Realtime(_) => None,
                    });
                    let sequence = info.map_or(0, |info| info.sequence.into());
                    state.flipped(node, crtc, time, sequence);
                }
                DrmEvent::Error(problem) => tracing::warn!("a graphics card: {problem}"),
            })?;
        let mut card = Card {
            node,
            manager,
            monitors: Vec::new(),
            headsets: Vec::new(),
            token,
        };
        scan(&mut card);
        hardware.cards.push(card);
        if hardware.leasing.iter().all(|l| l.node != node) {
            let trusted = crate::wayland::is_trusted;
            match DrmLeaseState::new_with_filter::<State, _>(&self.dh, &node, trusted) {
                Ok(state) => hardware.leasing.push(Leasing {
                    node,
                    state,
                    offered: Vec::new(),
                    leases: Vec::new(),
                }),
                Err(problem) => tracing::warn!("no headsets on a graphics card: {problem}"),
            }
        }
        hardware.offer_headsets();
        Ok(())
    }

    fn flipped(&mut self, node: DrmNode, crtc: crtc::Handle, time: Option<Duration>, count: u64) {
        let Some(hardware) = &mut self.backend.hardware else {
            return;
        };
        let monitors = hardware.cards.iter_mut().filter(|c| c.node == node);
        let mut monitors = monitors.flat_map(|c| &mut c.monitors);
        let own = |m: &&mut Monitor| m.pipe.as_ref().is_some_and(|pipe| pipe.crtc() == crtc);
        let Some(monitor) = monitors.find(own) else {
            return;
        };
        let name = monitor.head.name.clone();
        let done = monitor.pipe.as_mut().map(|pipe| pipe.frame_submitted());
        let shown = match done {
            Some(Ok(shown)) => shown,
            Some(Err(problem)) => {
                tracing::warn!("{name}: {problem}");
                None
            }
            None => None,
        };
        let mut flags = Kind::Vsync | Kind::HwCompletion;
        if time.is_some() {
            flags |= Kind::HwClock;
        }
        let time = time.unwrap_or_else(|| self.now());
        self.presented(&name, shown, time, count, flags);
    }

    /// Another session is shown.
    fn pause(&mut self) {
        if let Some(hardware) = &mut self.backend.hardware {
            hardware.libinput.suspend();
            for card in &mut hardware.cards {
                card.manager.pause();
            }
            for leasing in &mut hardware.leasing {
                leasing.state.suspend();
            }
        }
        self.forget_keys();
    }

    fn resume(&mut self) {
        if let Some(hardware) = &mut self.backend.hardware {
            if hardware.libinput.resume().is_err() {
                tracing::warn!("the mouse and the keyboard didn't come back");
            }
            for card in &mut hardware.cards {
                if let Err(problem) = card.manager.activate(true) {
                    tracing::warn!("a graphics card didn't come back: {problem}");
                }
                scan(card);
            }
            for leasing in &mut hardware.leasing {
                leasing.state.resume::<State>();
            }
            hardware.offer_headsets();
        }
        for screen in &mut self.screens {
            screen.waiting = false;
        }
        self.apply_monitors();
        self.redraw();
    }
}

/// The size of the monitor's picture as it is seen, with how it is turned.
pub(crate) fn seen_size(output: &Output) -> Size<i32, Physical> {
    let size = output
        .current_mode()
        .map(|mode| mode.size)
        .unwrap_or_default();
    output.current_transform().transform_size(size)
}

//! One screen through the kernel's DRM mode-setting interface: a connected connector, its
//! preferred mode and a "dumb" buffer in main memory that frames are copied into. Every DRM driver
//! offers this, so no GPU driver is involved.

use std::ffi::{c_ulong, c_void};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

use super::ffi::{ioctl_value, ioctl_with, mmap, munmap, open_device, request};

const CONNECTED: u32 = 1;
const PREFERRED: u32 = 1 << 3;
const PROT_READ_WRITE: i32 = 3;
const MAP_SHARED: i32 = 1;
const ENOSYS: i32 = 38;

#[repr(C)]
#[derive(Default)]
struct Resources {
    fb_ids: u64,
    crtc_ids: u64,
    connector_ids: u64,
    encoder_ids: u64,
    fbs: u32,
    crtcs: u32,
    connectors: u32,
    encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Mode {
    clock: u32,
    /// Width, sync start and end, total and skew.
    horizontal: [u16; 5],
    /// Height, sync start and end, total and scan.
    vertical: [u16; 5],
    refresh: u32,
    flags: u32,
    kind: u32,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct Crtc {
    connectors: u64,
    connector_count: u32,
    id: u32,
    fb: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: Mode,
}

#[repr(C)]
#[derive(Default)]
struct Encoder {
    id: u32,
    kind: u32,
    crtc: u32,
    possible_crtcs: u32,
    possible_clones: u32,
}

#[repr(C)]
#[derive(Default)]
struct Connector {
    encoder_ids: u64,
    modes: u64,
    properties: u64,
    property_values: u64,
    mode_count: u32,
    property_count: u32,
    encoder_count: u32,
    encoder: u32,
    id: u32,
    kind: u32,
    kind_id: u32,
    connection: u32,
    width_mm: u32,
    height_mm: u32,
    subpixel: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct Framebuffer {
    id: u32,
    width: u32,
    height: u32,
    pitch: u32,
    bpp: u32,
    depth: u32,
    handle: u32,
}

#[repr(C)]
#[derive(Default)]
struct CreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

#[repr(C)]
struct Dirty {
    fb: u32,
    flags: u32,
    color: u32,
    clip_count: u32,
    clips: u64,
}

const fn drm<T>(number: u8) -> c_ulong {
    request(3, b'd', number, std::mem::size_of::<T>())
}

const SET_MASTER: c_ulong = request(0, b'd', 0x1e, 0);
const DROP_MASTER: c_ulong = request(0, b'd', 0x1f, 0);
const GET_RESOURCES: c_ulong = drm::<Resources>(0xa0);
const GET_CRTC: c_ulong = drm::<Crtc>(0xa1);
const SET_CRTC: c_ulong = drm::<Crtc>(0xa2);
const GET_ENCODER: c_ulong = drm::<Encoder>(0xa6);
const GET_CONNECTOR: c_ulong = drm::<Connector>(0xa7);
const ADD_FB: c_ulong = drm::<Framebuffer>(0xae);
const REMOVE_FB: c_ulong = drm::<u32>(0xaf);
const DIRTY_FB: c_ulong = drm::<Dirty>(0xb1);
const CREATE_DUMB: c_ulong = drm::<CreateDumb>(0xb2);
const MAP_DUMB: c_ulong = drm::<MapDumb>(0xb3);
const DESTROY_DUMB: c_ulong = drm::<u32>(0xb4);

/// A screen showing our buffer. Dropping it puts back what the screen showed before.
pub(super) struct Screen {
    file: File,
    pub(super) width: u32,
    pub(super) height: u32,
    connector: u32,
    crtc: u32,
    before: Crtc,
    buffer: u32,
    fb: u32,
    /// Bytes per row of the buffer.
    pitch: usize,
    map: *mut u8,
    length: usize,
    /// What the buffer holds.
    shown: Vec<u32>,
}

fn missing(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, what.to_owned())
}

fn cards() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir("/dev/dri") else {
        return Vec::new();
    };
    let mut cards: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.as_encoded_bytes().starts_with(b"card"))
        })
        .collect();
    cards.sort();
    cards
}

/// The ids of the CRTCs and connectors of a card.
fn resources(file: &File) -> io::Result<(Vec<u32>, Vec<u32>)> {
    let mut counts = Resources::default();
    ioctl_with(file, GET_RESOURCES, &mut counts)?;
    let mut crtcs = vec![0u32; counts.crtcs as usize];
    let mut connectors = vec![0u32; counts.connectors as usize];
    let mut filled = Resources {
        crtc_ids: crtcs.as_mut_ptr() as u64,
        connector_ids: connectors.as_mut_ptr() as u64,
        crtcs: counts.crtcs,
        connectors: counts.connectors,
        ..Resources::default()
    };
    ioctl_with(file, GET_RESOURCES, &mut filled)?;
    crtcs.truncate(filled.crtcs as usize);
    connectors.truncate(filled.connectors as usize);
    Ok((crtcs, connectors))
}

/// A connector's state, modes and encoders, when something is plugged into it.
fn connector(file: &File, id: u32) -> io::Result<Option<(Connector, Mode, Vec<u32>)>> {
    // Asking with no room for modes makes the driver look at the connector again.
    let mut counts = Connector {
        id,
        ..Connector::default()
    };
    ioctl_with(file, GET_CONNECTOR, &mut counts)?;
    if counts.connection != CONNECTED || counts.mode_count == 0 {
        return Ok(None);
    }
    let mut modes = vec![Mode::default(); counts.mode_count as usize];
    let mut encoders = vec![0u32; counts.encoder_count as usize];
    let mut filled = Connector {
        id,
        modes: modes.as_mut_ptr() as u64,
        encoder_ids: encoders.as_mut_ptr() as u64,
        mode_count: counts.mode_count,
        encoder_count: counts.encoder_count,
        ..Connector::default()
    };
    ioctl_with(file, GET_CONNECTOR, &mut filled)?;
    modes.truncate(filled.mode_count as usize);
    encoders.truncate(filled.encoder_count as usize);
    let mode = modes
        .iter()
        .find(|m| m.kind & PREFERRED != 0)
        .or(modes.first());
    Ok(mode.map(|&mode| (filled, mode, encoders)))
}

/// A CRTC that can drive the connector: the one it already uses, else one an encoder allows.
fn crtc_for(file: &File, connector: &Connector, encoders: &[u32], crtcs: &[u32]) -> Option<u32> {
    let encoder = |id: u32| {
        let mut encoder = Encoder {
            id,
            ..Encoder::default()
        };
        ioctl_with(file, GET_ENCODER, &mut encoder).ok()?;
        Some(encoder)
    };
    if let Some(current) = encoder(connector.encoder).filter(|e| e.crtc != 0) {
        return Some(current.crtc);
    }
    encoders.iter().filter_map(|&id| encoder(id)).find_map(|e| {
        crtcs
            .iter()
            .enumerate()
            .find_map(|(i, &crtc)| (e.possible_crtcs & (1 << i) != 0).then_some(crtc))
    })
}

impl Screen {
    /// The first connected screen of the first card that has one.
    pub(super) fn open() -> io::Result<Screen> {
        let mut error = missing("no DRM card in /dev/dri");
        for path in cards() {
            match Screen::open_card(&path) {
                Ok(screen) => return Ok(screen),
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    fn open_card(path: &std::path::Path) -> io::Result<Screen> {
        let file = open_device(path)?;
        // The first to open a card is its master already; this fails while another program is.
        ioctl_value(&file, SET_MASTER, 0)?;
        let (crtcs, connectors) = resources(&file)?;
        for id in connectors {
            let Some((found, mode, encoders)) = connector(&file, id)? else {
                continue;
            };
            let Some(crtc) = crtc_for(&file, &found, &encoders, &crtcs) else {
                continue;
            };
            return Screen::set_up(file, found.id, crtc, mode);
        }
        Err(missing("no connected screen"))
    }

    fn set_up(file: File, connector: u32, crtc: u32, mode: Mode) -> io::Result<Screen> {
        let mut before = Crtc {
            id: crtc,
            ..Crtc::default()
        };
        ioctl_with(&file, GET_CRTC, &mut before)?;
        let (width, height) = (u32::from(mode.horizontal[0]), u32::from(mode.vertical[0]));
        let mut dumb = CreateDumb {
            width,
            height,
            bpp: 32,
            ..CreateDumb::default()
        };
        ioctl_with(&file, CREATE_DUMB, &mut dumb)?;
        // From here `Drop` releases what was made, whichever step fails.
        let mut screen = Screen {
            file,
            width,
            height,
            connector,
            crtc,
            before,
            buffer: dumb.handle,
            fb: 0,
            pitch: dumb.pitch as usize,
            map: std::ptr::null_mut(),
            length: usize::try_from(dumb.size).map_err(|_| missing("screen too large"))?,
            shown: Vec::new(),
        };
        // 32 bits with a depth of 24 is XRGB8888, which every driver scans out.
        let mut fb = Framebuffer {
            width,
            height,
            pitch: dumb.pitch,
            bpp: 32,
            depth: 24,
            handle: dumb.handle,
            ..Framebuffer::default()
        };
        ioctl_with(&screen.file, ADD_FB, &mut fb)?;
        screen.fb = fb.id;
        let mut map = MapDumb {
            handle: dumb.handle,
            ..MapDumb::default()
        };
        ioctl_with(&screen.file, MAP_DUMB, &mut map)?;
        // SAFETY: the offset and length are the ones the kernel gave for this buffer.
        let address = unsafe {
            mmap(
                std::ptr::null_mut(),
                screen.length,
                PROT_READ_WRITE,
                MAP_SHARED,
                screen.file.as_raw_fd(),
                map.offset as i64,
            )
        };
        if address as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        screen.map = address.cast();
        // SAFETY: the mapping holds `length` bytes.
        unsafe { screen.map.write_bytes(0, screen.length) };
        let connectors = [screen.connector];
        let mut set = Crtc {
            connectors: connectors.as_ptr() as u64,
            connector_count: 1,
            id: crtc,
            fb: screen.fb,
            mode_valid: 1,
            mode,
            ..Crtc::default()
        };
        ioctl_with(&screen.file, SET_CRTC, &mut set)?;
        Ok(screen)
    }

    /// An error when the card is gone, as when a native driver replaces the firmware's.
    pub(super) fn check(&self) -> io::Result<()> {
        let mut crtc = Crtc {
            id: self.crtc,
            ..Crtc::default()
        };
        ioctl_with(&self.file, GET_CRTC, &mut crtc)
    }

    /// Shows `pixels`, `width * height` of `0x00RRGGBB`, copying only the rows that changed.
    pub(super) fn present(&mut self, pixels: &[u32]) -> io::Result<()> {
        let width = self.width as usize;
        let height = self.height as usize;
        assert_eq!(pixels.len(), width * height);
        assert!(self.pitch >= width * 4 && self.pitch * height <= self.length);
        let fresh = self.shown.len() != pixels.len();
        let mut changed: Option<(usize, usize)> = None;
        for (y, row) in pixels.chunks_exact(width).enumerate() {
            if !fresh && self.shown[y * width..][..width] == *row {
                continue;
            }
            // SAFETY: row `y` of the mapping holds `pitch >= width * 4` bytes, checked above, and
            // the mapping is page aligned.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    row.as_ptr(),
                    self.map.add(y * self.pitch).cast(),
                    width,
                );
            }
            changed = Some((changed.map_or(y, |c| c.0), y + 1));
        }
        let Some((top, bottom)) = changed else {
            return Ok(());
        };
        self.shown.clear();
        self.shown.extend_from_slice(pixels);
        // Drivers that copy the buffer to the screen, such as virtio-gpu, need to be told.
        let clip = [0u16, top as u16, self.width as u16, bottom as u16];
        let mut dirty = Dirty {
            fb: self.fb,
            flags: 0,
            color: 0,
            clip_count: 1,
            clips: clip.as_ptr() as u64,
        };
        match ioctl_with(&self.file, DIRTY_FB, &mut dirty) {
            Err(e) if e.raw_os_error() != Some(ENOSYS) => Err(e),
            _ => Ok(()),
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // Failures are left: closing the card releases everything, and the console takes over.
        if self.before.mode_valid != 0 && self.before.fb != 0 {
            let connectors = [self.connector];
            let mut before = std::mem::take(&mut self.before);
            before.connectors = connectors.as_ptr() as u64;
            before.connector_count = 1;
            let _ = ioctl_with(&self.file, SET_CRTC, &mut before);
        }
        if !self.map.is_null() {
            // SAFETY: the mapping is ours, of this length, and no longer used.
            unsafe { munmap(self.map.cast::<c_void>(), self.length) };
        }
        if self.fb != 0 {
            let _ = ioctl_with(&self.file, REMOVE_FB, &mut self.fb);
        }
        let _ = ioctl_with(&self.file, DESTROY_DUMB, &mut self.buffer);
        let _ = ioctl_value(&self.file, DROP_MASTER, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures_match_the_kernel_sizes() {
        assert_eq!(std::mem::size_of::<Resources>(), 64);
        assert_eq!(std::mem::size_of::<Mode>(), 68);
        assert_eq!(std::mem::size_of::<Crtc>(), 104);
        assert_eq!(std::mem::size_of::<Connector>(), 80);
        assert_eq!(std::mem::size_of::<Dirty>(), 24);
        assert_eq!(GET_RESOURCES, 0xc040_64a0);
        assert_eq!(SET_CRTC, 0xc068_64a2);
        assert_eq!(CREATE_DUMB, 0xc020_64b2);
        assert_eq!(SET_MASTER, 0x641e);
    }
}

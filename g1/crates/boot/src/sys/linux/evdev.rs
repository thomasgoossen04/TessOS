//! Keyboards under `/dev/input`, found by rescanning it and held exclusively, so their keys reach
//! neither the console nor another program.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::ffi::{LONG_BYTES, ioctl_value, ioctl_with, open_device, request};

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_LED: u16 = 0x11;
const SYN_DROPPED: u16 = 3;
const LED_NUM: u16 = 0;
const LED_CAPS: u16 = 1;
const KEY_ENTER: usize = 28;
const KEY_A: usize = 30;
const KEY_Z: usize = 44;
/// Bytes of a bit set over every key code.
const KEY_BYTES: usize = 96;
/// A `struct input_event`: two longs of time, then type, code and value.
const EVENT_BYTES: usize = 2 * LONG_BYTES + 8;

const GRAB: std::ffi::c_ulong = request(1, b'E', 0x90, 4);

/// Something a keyboard reported.
pub(super) enum Report {
    Press(u16),
    Release(u16),
    /// The kernel dropped events, or the keyboard went away: releases may be missing.
    Lost,
}

struct Device {
    path: PathBuf,
    file: File,
}

#[derive(Default)]
pub(super) struct Keyboards {
    devices: Vec<Device>,
}

fn bit(bits: &[u8], at: usize) -> bool {
    bits.get(at / 8).is_some_and(|b| b & (1 << (at % 8)) != 0)
}

/// Whether the device has letter keys and Enter, unlike a power button or a mouse.
fn is_keyboard(file: &File) -> bool {
    let mut keys = [0u8; KEY_BYTES];
    let supported = request(2, b'E', 0x20 + EV_KEY as u8, KEY_BYTES);
    ioctl_with(file, supported, &mut keys).is_ok()
        && [KEY_A, KEY_Z, KEY_ENTER].iter().all(|&k| bit(&keys, k))
}

fn open(path: &Path) -> Option<File> {
    let file = open_device(path).ok()?;
    if !is_keyboard(&file) {
        return None;
    }
    // Someone else holding it is left to them; the next scan tries again.
    ioctl_value(&file, GRAB, 1).ok()?;
    Some(file)
}

impl Keyboards {
    /// Takes the keyboards that have appeared since the last scan.
    pub(super) fn scan(&mut self) {
        let Ok(entries) = std::fs::read_dir("/dev/input") else {
            return;
        };
        for path in entries.flatten().map(|e| e.path()) {
            let is_event = path
                .file_name()
                .is_some_and(|n| n.as_encoded_bytes().starts_with(b"event"));
            if is_event
                && !self.devices.iter().any(|d| d.path == path)
                && let Some(file) = open(&path)
            {
                self.devices.push(Device { path, file });
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    pub(super) fn files(&self) -> Vec<&File> {
        self.devices.iter().map(|d| &d.file).collect()
    }

    /// What happened since the last read. Keyboards that were unplugged are let go.
    pub(super) fn read(&mut self, out: &mut Vec<Report>) {
        self.devices.retain_mut(|device| {
            let mut buffer = [0u8; EVENT_BYTES * 64];
            loop {
                match device.file.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        for event in buffer[..read].as_chunks::<EVENT_BYTES>().0 {
                            out.extend(report(&event[2 * LONG_BYTES..]));
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        out.push(Report::Lost);
                        return false;
                    }
                }
            }
            true
        });
    }

    /// Whether any key is down on any keyboard.
    pub(super) fn any_key_down(&self) -> bool {
        let held = request(2, b'E', 0x18, KEY_BYTES);
        self.devices.iter().any(|device| {
            let mut keys = [0u8; KEY_BYTES];
            ioctl_with(&device.file, held, &mut keys).is_ok() && keys.iter().any(|&b| b != 0)
        })
    }

    pub(super) fn set_lights(&mut self, (caps, num): (bool, bool)) {
        let mut events = [0u8; EVENT_BYTES * 3];
        let states = [
            (EV_LED, LED_CAPS, caps),
            (EV_LED, LED_NUM, num),
            (EV_SYN, 0, false),
        ];
        for (event, (kind, code, on)) in events
            .as_chunks_mut::<EVENT_BYTES>()
            .0
            .iter_mut()
            .zip(states)
        {
            let fields = &mut event[2 * LONG_BYTES..];
            fields[0..2].copy_from_slice(&kind.to_ne_bytes());
            fields[2..4].copy_from_slice(&code.to_ne_bytes());
            fields[4..8].copy_from_slice(&i32::from(on).to_ne_bytes());
        }
        for device in &mut self.devices {
            // A keyboard without lights ignores them.
            let _ = device.file.write_all(&events);
        }
    }
}

/// Reads the type, code and value of an event. The kernel's own repeats (value 2) are dropped, as
/// not every keyboard sends them.
fn report(fields: &[u8]) -> Option<Report> {
    let kind = u16::from_ne_bytes([fields[0], fields[1]]);
    let code = u16::from_ne_bytes([fields[2], fields[3]]);
    let value = i32::from_ne_bytes([fields[4], fields[5], fields[6], fields[7]]);
    match (kind, code, value) {
        (EV_KEY, _, 1) => Some(Report::Press(code)),
        (EV_KEY, _, 0) => Some(Report::Release(code)),
        (EV_SYN, SYN_DROPPED, _) => Some(Report::Lost),
        _ => None,
    }
}

//! The virtual security key of `tess-vault`. systemd starts it as root for each connection to
//! `/run/tess-vault-key.sock`, with the connection as its input and output. It adds a FIDO key to
//! the computer and carries its reports of 64 bytes both ways, until the connection ends.
//!
//! `/dev/uhid` could just as well add a keyboard, which is why the owner's programs don't get it.
//! This adds nothing but a FIDO key, and knows nothing of passkeys.

#![allow(clippy::print_stderr)]

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::process::ExitCode;

const REPORT: usize = 64;

/// What the kernel calls the events of `/dev/uhid` in `linux/uhid.h`.
const OUTPUT: u32 = 6;
const GET_REPORT: u32 = 9;
const GET_REPORT_REPLY: u32 = 10;
const CREATE2: u32 = 11;
const INPUT2: u32 = 12;
const SET_REPORT: u32 = 13;
const SET_REPORT_REPLY: u32 = 14;
/// The largest event: its type, and what creates a device.
const EVENT: usize = 4 + 128 + 64 + 64 + 2 + 2 + 4 * 4 + 4096;

const BUS_USB: u16 = 3;
/// The Linux Foundation's number for devices made in software.
const VENDOR: u32 = 0x1d6b;
const PRODUCT: u32 = 0x0104;

/// Reports of 64 bytes in and out on the usage page of FIDO, as its CTAP specification has it.
const DESCRIPTOR: [u8; 34] = [
    0x06, 0xd0, 0xf1, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x20, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08,
    0x95, 0x40, 0x81, 0x02, 0x09, 0x21, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x95, 0x40, 0x91,
    0x02, 0xc0,
];

fn create() -> Vec<u8> {
    let mut event = CREATE2.to_ne_bytes().to_vec();
    event.extend(b"TessOS Passwords");
    event.resize(4 + 128 + 64 + 64, 0);
    event.extend((DESCRIPTOR.len() as u16).to_ne_bytes());
    event.extend(BUS_USB.to_ne_bytes());
    for number in [VENDOR, PRODUCT, 0, 0] {
        event.extend(number.to_ne_bytes());
    }
    event.extend(DESCRIPTOR);
    event
}

fn input(report: &[u8; REPORT]) -> Vec<u8> {
    let mut event = INPUT2.to_ne_bytes().to_vec();
    event.extend((REPORT as u16).to_ne_bytes());
    event.extend(report);
    event
}

/// What a program wrote to the key. The number of the report comes first, and is 0.
fn output(event: &[u8]) -> Option<&[u8]> {
    let size = event.get(4 + 4096..4 + 4096 + 2)?;
    let size = usize::from(u16::from_ne_bytes(size.try_into().ok()?));
    let data = event.get(4..4 + 4096)?.get(..size)?;
    match size {
        REPORT => Some(data),
        _ if size == REPORT + 1 => Some(&data[1..]),
        _ => None,
    }
}

/// The key has no other reports. Without this answer the program that asks would wait.
fn refusal(kind: u32, event: &[u8]) -> Option<Vec<u8>> {
    const EIO: u16 = 5;
    let reply = match kind {
        GET_REPORT => GET_REPORT_REPLY,
        SET_REPORT => SET_REPORT_REPLY,
        _ => return None,
    };
    let mut answer = reply.to_ne_bytes().to_vec();
    answer.extend(event.get(4..8)?);
    answer.extend(EIO.to_ne_bytes());
    Some(answer)
}

/// Carries what the connection says to the key, until it ends.
fn feed(mut device: File) -> io::Result<()> {
    let mut from = io::stdin().lock();
    let mut report = [0; REPORT];
    while from.read_exact(&mut report).is_ok() {
        device.write_all(&input(&report))?;
    }
    Ok(())
}

fn run() -> io::Result<()> {
    let mut device = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/uhid")?;
    device.write_all(&create())?;
    let feeder = device.try_clone()?;
    std::thread::spawn(move || {
        // The kernel takes the key away when this process ends.
        let ended = feed(feeder);
        std::process::exit(i32::from(ended.is_err()));
    });
    let mut to = io::stdout().lock();
    let mut event = vec![0; EVENT];
    loop {
        event.fill(0);
        if device.read(&mut event)? < 4 {
            continue;
        }
        let kind = u32::from_ne_bytes([event[0], event[1], event[2], event[3]]);
        if kind == OUTPUT {
            if let Some(report) = output(&event) {
                to.write_all(report)?;
                to.flush()?;
            }
        } else if let Some(answer) = refusal(kind, &event) {
            device.write_all(&answer)?;
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tess-vault-key: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_laid_out_as_the_kernel_reads_them() {
        let event = create();
        assert_eq!(event.len(), 4 + 276 + DESCRIPTOR.len());
        assert_eq!(event[4 + 256..4 + 260], [34, 0, 3, 0]);
        assert_eq!(event[4 + 276..], DESCRIPTOR);
        assert_eq!(input(&[7; REPORT]).len(), 4 + 2 + REPORT);
    }

    #[test]
    fn only_whole_reports_are_carried() {
        let mut event = vec![0; EVENT];
        event[5..69].fill(9);
        event[4100..4102].copy_from_slice(&65u16.to_ne_bytes());
        assert_eq!(output(&event), Some(&[9; REPORT][..]));
        event[4100..4102].copy_from_slice(&5000u16.to_ne_bytes());
        assert_eq!(output(&event), None);
        event[4100..4102].copy_from_slice(&3u16.to_ne_bytes());
        assert_eq!(output(&event), None);
        assert_eq!(refusal(OUTPUT, &event), None);
        assert_eq!(refusal(GET_REPORT, &event).map(|a| a.len()), Some(10));
    }
}

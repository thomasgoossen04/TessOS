//! The Windows console in virtual terminal mode, which speaks the same escape sequences as a Unix
//! terminal.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

use crate::Size;

type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputRecord {
    event_type: u16,
    padding: u16,
    /// The members of `KEY_EVENT_RECORD`, read when `event_type` is `KEY_EVENT`.
    key_down: i32,
    repeat: u16,
    virtual_key: u16,
    scan_code: u16,
    unit: u16,
    control: u32,
}

#[repr(C)]
#[derive(Default)]
struct ScreenBufferInfo {
    size: [i16; 2],
    cursor: [i16; 2],
    attributes: u16,
    /// Left, top, right, bottom, inclusive.
    window: [i16; 4],
    maximum_window: [i16; 2],
}

const KEY_EVENT: u16 = 1;
const PROCESSED_INPUT: u32 = 0x1;
const LINE_INPUT: u32 = 0x2;
const ECHO_INPUT: u32 = 0x4;
const WINDOW_INPUT: u32 = 0x8;
const MOUSE_INPUT: u32 = 0x10;
const QUICK_EDIT: u32 = 0x40;
const EXTENDED_FLAGS: u32 = 0x80;
const VIRTUAL_TERMINAL_INPUT: u32 = 0x200;
const PROCESSED_OUTPUT: u32 = 0x1;
const VIRTUAL_TERMINAL_PROCESSING: u32 = 0x4;
const NO_AUTO_RETURN: u32 = 0x8;
const UTF_8: u32 = 65001;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleMode(console: Handle, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: Handle, mode: u32) -> i32;
    fn GetConsoleOutputCP() -> u32;
    fn SetConsoleOutputCP(code_page: u32) -> i32;
    fn GetConsoleScreenBufferInfo(console: Handle, info: *mut ScreenBufferInfo) -> i32;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn GetNumberOfConsoleInputEvents(console: Handle, count: *mut u32) -> i32;
    fn ReadConsoleInputW(
        console: Handle,
        records: *mut InputRecord,
        length: u32,
        read: *mut u32,
    ) -> i32;
}

fn check(result: i32) -> io::Result<()> {
    match result {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

pub(crate) struct Console {
    input: File,
    output: File,
    input_mode: u32,
    output_mode: u32,
    code_page: u32,
    /// The first half of a surrogate pair whose second half is still to come.
    high_surrogate: AtomicU16,
}

impl Console {
    pub(crate) fn open() -> io::Result<Console> {
        let open = |name| File::options().read(true).write(true).open(name);
        let (input, output) = (open("CONIN$")?, open("CONOUT$")?);
        let (mut input_mode, mut output_mode) = (0, 0);
        // SAFETY: the handles are open consoles and the pointers are to locals.
        check(unsafe { GetConsoleMode(input.as_raw_handle(), &mut input_mode) })?;
        // SAFETY: as above.
        check(unsafe { GetConsoleMode(output.as_raw_handle(), &mut output_mode) })?;
        // SAFETY: takes nothing.
        let code_page = unsafe { GetConsoleOutputCP() };
        let console = Console {
            input,
            output,
            input_mode,
            output_mode,
            code_page,
            high_surrogate: AtomicU16::new(0),
        };
        let off =
            PROCESSED_INPUT | LINE_INPUT | ECHO_INPUT | WINDOW_INPUT | MOUSE_INPUT | QUICK_EDIT;
        let raw = input_mode & !off | EXTENDED_FLAGS | VIRTUAL_TERMINAL_INPUT;
        let vt = output_mode | PROCESSED_OUTPUT | VIRTUAL_TERMINAL_PROCESSING | NO_AUTO_RETURN;
        // SAFETY: the handles are open consoles.
        let done = unsafe {
            check(SetConsoleMode(console.input.as_raw_handle(), raw))
                .and_then(|()| check(SetConsoleMode(console.output.as_raw_handle(), vt)))
                .and_then(|()| check(SetConsoleOutputCP(UTF_8)))
        };
        if done.is_err() {
            console.restore();
        }
        done.map(|()| console)
    }

    pub(crate) fn restore(&self) {
        // SAFETY: the handles are open consoles and the values are the ones they had.
        unsafe {
            SetConsoleMode(self.input.as_raw_handle(), self.input_mode);
            SetConsoleMode(self.output.as_raw_handle(), self.output_mode);
            SetConsoleOutputCP(self.code_page);
        }
    }

    pub(crate) fn size(&self) -> Size {
        let mut info = ScreenBufferInfo::default();
        // SAFETY: the handle is an open console and `info` has the layout the call writes.
        if unsafe { GetConsoleScreenBufferInfo(self.output.as_raw_handle(), &mut info) } == 0 {
            return Size {
                width: 80,
                height: 24,
            };
        }
        let [left, top, right, bottom] = info.window;
        Size {
            width: (right - left + 1).max(1) as u16,
            height: (bottom - top + 1).max(1) as u16,
        }
    }

    pub(crate) fn write_all(&self, bytes: &[u8]) -> io::Result<()> {
        (&self.output).write_all(bytes)
    }

    /// Appends what has arrived to `out`; `false` if nothing did within `timeout`.
    pub(crate) fn read(&self, timeout: Duration, out: &mut Vec<u8>) -> io::Result<bool> {
        let start = Instant::now();
        let handle = self.input.as_raw_handle();
        loop {
            let left = timeout.saturating_sub(start.elapsed());
            let milliseconds = u32::try_from(left.as_millis()).unwrap_or(u32::MAX - 1);
            // SAFETY: the handle is an open console.
            unsafe { WaitForSingleObject(handle, milliseconds) };
            let mut count = 0;
            // SAFETY: as above; `count` is a local.
            check(unsafe { GetNumberOfConsoleInputEvents(handle, &mut count) })?;
            let mut units = Vec::new();
            if count > 0 {
                let mut records = [InputRecord::default(); 128];
                // SAFETY: at most `records.len()` records are written, and waiting events are
                // there, so the call doesn't block.
                check(unsafe { ReadConsoleInputW(handle, records.as_mut_ptr(), 128, &mut count) })?;
                for record in &records[..count as usize] {
                    if record.event_type == KEY_EVENT && record.key_down != 0 && record.unit != 0 {
                        units.extend(std::iter::repeat_n(
                            record.unit,
                            usize::from(record.repeat.max(1)),
                        ));
                    }
                }
            }
            if !units.is_empty() {
                let high = self.high_surrogate.swap(0, Ordering::Relaxed);
                if high != 0 {
                    units.insert(0, high);
                }
                if let Some(&last) = units.last()
                    && (0xd800..0xdc00).contains(&last)
                {
                    self.high_surrogate.store(last, Ordering::Relaxed);
                    units.pop();
                }
                out.extend_from_slice(String::from_utf16_lossy(&units).as_bytes());
                return Ok(true);
            }
            if start.elapsed() >= timeout {
                return Ok(false);
            }
        }
    }
}

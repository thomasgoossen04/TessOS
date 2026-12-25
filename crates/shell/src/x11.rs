//! The little of the X11 protocol that telling programs their scale and hearing their requests to be
//! dragged take: atoms, properties, owning a selection and messages to the root window. Spoken over the server's socket, so that nothing links to Xlib.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const CHANGE_PROPERTY: u8 = 18;
const CHANGE_WINDOW_ATTRIBUTES: u8 = 2;
const CREATE_WINDOW: u8 = 1;
const GET_PROPERTY: u8 = 20;
const GET_SELECTION_OWNER: u8 = 23;
const INTERN_ATOM: u8 = 16;
const SEND_EVENT: u8 = 25;
const SET_SELECTION_OWNER: u8 = 22;

const CLIENT_MESSAGE: u8 = 33;
const EVENT_MASK: u32 = 1 << 11;
const GENERIC_EVENT: u8 = 35;
const INPUT_ONLY: u16 = 2;
const STRUCTURE_NOTIFY: u32 = 1 << 17;
const SUBSTRUCTURE_NOTIFY: u32 = 1 << 19;
/// The bit of an event's code that says another program sent it.
const SENT: u8 = 0x80;

/// Atoms every server has.
pub(crate) const RESOURCE_MANAGER: u32 = 23;
pub(crate) const STRING: u32 = 31;

pub(crate) struct Connection {
    stream: UnixStream,
    pub(crate) root: u32,
    /// The first id this client may give a window.
    pub(crate) window: u32,
}

/// What a program tells the window manager about `window`.
#[derive(Debug, PartialEq)]
pub(crate) struct Message {
    pub(crate) window: u32,
    pub(crate) kind: u32,
    pub(crate) data: [u32; 5],
}

/// The message in an event, if it is one of 32-bit words.
fn message(event: &[u8]) -> Option<Message> {
    if event.first()? & !SENT != CLIENT_MESSAGE || *event.get(1)? != 32 {
        return None;
    }
    let mut data = [0; 5];
    for (i, word) in data.iter_mut().enumerate() {
        *word = u32_at(event, 12 + 4 * i).ok()?;
    }
    Some(Message {
        window: u32_at(event, 4).ok()?,
        kind: u32_at(event, 8).ok()?,
        data,
    })
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn u32_at(data: &[u8], at: usize) -> io::Result<u32> {
    data.get(at..at + 4)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| bad("the X server's answer is too short"))
}

fn pad(data: &mut Vec<u8>) {
    data.resize(data.len().next_multiple_of(4), 0);
}

/// A request with its length, `body` following the first four bytes.
fn request(opcode: u8, detail: u8, body: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = vec![opcode, detail, 0, 0];
    out.extend(body);
    pad(&mut out);
    let words = u16::try_from(out.len() / 4).map_err(|_| bad("too much for one X request"))?;
    out[2..4].copy_from_slice(&words.to_le_bytes());
    Ok(out)
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The number of a display on this computer, such as `:0` or `:0.0`.
fn number(display: &str) -> Option<u32> {
    display.strip_prefix(':')?.split('.').next()?.parse().ok()
}

/// The root window of the first screen and the first free id, from what the server says of itself.
fn root_and_window(setup: &[u8]) -> io::Result<(u32, u32)> {
    let vendor = (u32_at(setup, 16)? & 0xffff) as usize;
    let formats = usize::from(*setup.get(21).ok_or_else(|| bad("no screen"))?);
    let screen = 32 + vendor.next_multiple_of(4) + 8 * formats;
    Ok((u32_at(setup, screen)?, u32_at(setup, 4)?))
}

impl Connection {
    /// Connects to `display`. Xwayland lets the owner's programs in without a cookie.
    pub(crate) fn open(display: &str) -> io::Result<Connection> {
        let number = number(display).ok_or_else(|| bad("DISPLAY is not on this computer"))?;
        let mut stream = UnixStream::connect(format!("/tmp/.X11-unix/X{number}"))?;
        // The first program to connect waits for Xwayland to start.
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        stream.write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
        let mut head = [0; 8];
        stream.read_exact(&mut head)?;
        let mut setup = vec![0; 4 * usize::from(u16::from_le_bytes([head[6], head[7]]))];
        stream.read_exact(&mut setup)?;
        if head[0] != 1 {
            return Err(bad("the X server refused the connection"));
        }
        let (root, window) = root_and_window(&setup)?;
        Ok(Connection {
            stream,
            root,
            window,
        })
    }

    fn send(&mut self, opcode: u8, detail: u8, body: &[u8]) -> io::Result<()> {
        self.stream.write_all(&request(opcode, detail, body)?)
    }

    /// The answer to the last request, without events that came in between.
    fn answer(&mut self) -> io::Result<Vec<u8>> {
        loop {
            let mut data = vec![0; 32];
            self.stream.read_exact(&mut data)?;
            match data[0] {
                0 => return Err(bad(&format!("the X server reports error {}", data[1]))),
                1 => {
                    let more = 4 * u32_at(&data, 4)? as usize;
                    data.resize(32 + more, 0);
                    self.stream.read_exact(&mut data[32..])?;
                    return Ok(data);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn atom(&mut self, name: &str) -> io::Result<u32> {
        let mut body = words(&[name.len() as u32]);
        body.extend(name.as_bytes());
        self.send(INTERN_ATOM, 0, &body)?;
        u32_at(&self.answer()?, 8)
    }

    /// Returns once the server has done everything asked so far.
    pub(crate) fn finish(&mut self) -> io::Result<()> {
        self.atom("STRING").map(drop)
    }

    /// The bytes of a property, empty when the window doesn't have it.
    pub(crate) fn property(&mut self, window: u32, name: u32, kind: u32) -> io::Result<Vec<u8>> {
        self.send(GET_PROPERTY, 0, &words(&[window, name, kind, 0, 1 << 20]))?;
        let mut answer = self.answer()?;
        let length = u32_at(&answer, 16)? as usize * usize::from(answer[1] / 8);
        answer.drain(..32);
        answer.truncate(length);
        Ok(answer)
    }

    pub(crate) fn set_property(
        &mut self,
        window: u32,
        name: u32,
        kind: u32,
        value: &[u8],
    ) -> io::Result<()> {
        let mut body = words(&[window, name, kind, 8, value.len() as u32]);
        body.extend(value);
        self.send(CHANGE_PROPERTY, 0, &body)
    }

    /// Makes [`Connection::window`], which is never shown.
    pub(crate) fn create_window(&mut self) -> io::Result<()> {
        let mut body = words(&[self.window, self.root, 0]);
        for half in [1, 1, 0, INPUT_ONLY] {
            body.extend(half.to_le_bytes());
        }
        body.extend(words(&[0, 0]));
        self.send(CREATE_WINDOW, 0, &body)
    }

    /// The window that owns `selection`, 0 for none.
    pub(crate) fn selection_owner(&mut self, selection: u32) -> io::Result<u32> {
        self.send(GET_SELECTION_OWNER, 0, &words(&[selection]))?;
        u32_at(&self.answer()?, 8)
    }

    /// Makes [`Connection::window`] the owner of `selection` until the connection ends, and tells
    /// the programs that wait for one.
    pub(crate) fn own_selection(&mut self, selection: u32) -> io::Result<()> {
        self.send(SET_SELECTION_OWNER, 0, &words(&[self.window, selection, 0]))?;
        let manager = self.atom("MANAGER")?;
        let mut body = words(&[self.root, STRUCTURE_NOTIFY]);
        body.extend([CLIENT_MESSAGE, 32, 0, 0]);
        body.extend(words(&[
            self.root,
            manager,
            0,
            selection,
            self.window,
            0,
            0,
        ]));
        self.send(SEND_EVENT, 0, &body)
    }

    /// Asks for the messages that programs send to the window manager, for [`Self::next_message`].
    pub(crate) fn hear_messages(&mut self) -> io::Result<()> {
        let body = words(&[self.root, EVENT_MASK, SUBSTRUCTURE_NOTIFY]);
        self.send(CHANGE_WINDOW_ATTRIBUTES, 0, &body)?;
        self.stream.set_read_timeout(None)
    }

    /// Waits for the next message; fails when the server ends.
    pub(crate) fn next_message(&mut self) -> io::Result<Message> {
        loop {
            let mut event = [0; 32];
            self.stream.read_exact(&mut event)?;
            match event[0] & !SENT {
                0 => return Err(bad(&format!("the X server reports error {}", event[1]))),
                GENERIC_EVENT => {
                    let more = 4 * u64::from(u32_at(&event, 4)?);
                    io::copy(&mut (&self.stream).take(more), &mut io::sink())?;
                }
                _ => {
                    if let Some(message) = message(&event) {
                        return Ok(message);
                    }
                }
            }
        }
    }

    /// Another handle that waits, without a limit, for the server to end.
    pub(crate) fn end(&self) -> io::Result<impl FnOnce() + Send + 'static> {
        let mut stream = self.stream.try_clone()?;
        stream.set_read_timeout(None)?;
        Ok(move || {
            let mut events = [0; 1024];
            while stream.read(&mut events).is_ok_and(|n| n > 0) {}
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_of_other_computers_are_refused() {
        assert_eq!(number(":0"), Some(0));
        assert_eq!(number(":12.0"), Some(12));
        assert_eq!(number("host:0"), None);
        assert_eq!(number(""), None);
    }

    #[test]
    fn requests_have_their_length_in_words() {
        let sent = request(INTERN_ATOM, 0, b"abcde").expect("request");
        assert_eq!(sent, b"\x10\0\x03\0abcde\0\0\0");
        assert!(request(CHANGE_PROPERTY, 0, &vec![0; 1 << 20]).is_err());
    }

    #[test]
    fn messages_are_told_from_other_events() {
        let mut event = vec![CLIENT_MESSAGE | SENT, 32, 9, 9];
        event.extend(words(&[0x2a_0043, 77, 10, 20, 8, 1, 0]));
        let expected = Message {
            window: 0x2a_0043,
            kind: 77,
            data: [10, 20, 8, 1, 0],
        };
        assert_eq!(message(&event), Some(expected));
        event[1] = 8;
        assert_eq!(message(&event), None);
        event[..2].copy_from_slice(&[22, 32]);
        assert_eq!(message(&event), None);
    }

    #[test]
    fn the_root_window_comes_after_vendor_and_formats() {
        let mut setup = words(&[1, 0x20_0000, 0x1f_ffff, 0]);
        setup.extend([5, 0, 0xff, 0xff, 1, 2]);
        setup.resize(32 + 8 + 16, 0);
        setup.extend(words(&[0x55]));
        assert_eq!(root_and_window(&setup).expect("setup"), (0x55, 0x20_0000));
        assert!(root_and_window(&setup[..40]).is_err());
    }
}

//! Address lists, EXTERNAL authentication and bounded reads of complete messages.

use crate::{
    Error, Result,
    sys::{self, Stream},
    wire,
};
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

pub(crate) const TIMEOUT: Duration = Duration::from_secs(25);

fn unescape(value: &str) -> Result<Vec<u8>> {
    let mut bytes = value.bytes();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut hex = || {
                bytes
                    .next()
                    .and_then(|b| (b as char).to_digit(16))
                    .ok_or(Error::Address)
            };
            out.push((hex()? * 16 + hex()?) as u8);
        } else {
            out.push(b)
        }
    }
    Ok(out)
}

pub(crate) fn open(address: &str) -> Result<Stream> {
    let mut last = Error::Address;
    for entry in address.split(';').filter_map(|s| s.strip_prefix("unix:")) {
        for (kind, name) in entry.split(',').filter_map(|s| s.split_once('=')) {
            if matches!(kind, "path" | "abstract") {
                match authenticate(kind, &unescape(name)?) {
                    Ok(stream) => return Ok(stream),
                    Err(e) => last = e,
                }
            }
        }
    }
    Err(last)
}

pub(crate) fn authenticate(kind: &str, name: &[u8]) -> Result<Stream> {
    let (mut socket, uid) = sys::connect(kind, name)?;
    socket.set_write_timeout(Some(TIMEOUT))?;
    socket.set_read_timeout(Some(TIMEOUT))?;
    let mut auth = String::from("\0AUTH EXTERNAL ");
    for byte in uid.bytes() {
        auth.push_str(&format!("{byte:02x}"))
    }
    writeln!(socket, "{auth}\r")?;
    let mut line = Vec::new();
    for byte in io::BufReader::new(&mut socket).bytes().take(512) {
        line.push(byte?);
        if line.ends_with(b"\r\n") {
            break;
        }
    }
    if !line.starts_with(b"OK ") || !line.ends_with(b"\r\n") {
        return Err(Error::Authentication);
    }
    socket.write_all(b"BEGIN\r\n")?;
    Ok(socket)
}

#[derive(Default)]
pub(crate) struct Frame {
    data: Vec<u8>,
    filled: usize,
}

impl Frame {
    pub(crate) fn read(
        &mut self,
        socket: &mut Stream,
        deadline: Option<Instant>,
    ) -> Result<Vec<u8>> {
        if self.data.is_empty() {
            self.data.resize(16, 0)
        }
        loop {
            while self.filled < self.data.len() {
                let timeout = match deadline {
                    Some(end) => Some(
                        end.checked_duration_since(Instant::now())
                            .filter(|d| !d.is_zero())
                            .ok_or(Error::Timeout)?,
                    ),
                    None => None,
                };
                socket.set_read_timeout(timeout)?;
                match socket.read(&mut self.data[self.filled..]) {
                    Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
                    Ok(n) => self.filled += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                        ) =>
                    {
                        return Err(Error::Timeout);
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            let size = wire::size(&self.data)?;
            if self.filled == size {
                self.filled = 0;
                return Ok(std::mem::take(&mut self.data));
            }
            self.data.resize(size, 0);
        }
    }
}

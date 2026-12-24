//! A program on a pseudoterminal that goes on while nobody looks. What it showed last is kept, so that
//! a terminal that comes back gets it again.

use std::io::{Read, Write};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use g1::ipc::Call;
use g1::proc::{Pty, PtySize, PtyWriter, spawn_pty};

use crate::protocol::{Input, Output};

/// How much of the output is kept.
const KEPT: usize = 1 << 20;

/// The private modes and keyboard settings a program turned on, which a terminal that gets only the
/// end of the output has to be told.
#[derive(Default)]
struct Modes {
    on: Vec<Vec<u8>>,
    keyboard: Vec<Vec<u8>>,
    /// The start of a sequence that goes on in the next output.
    rest: Vec<u8>,
}

impl Modes {
    fn follow(&mut self, output: &[u8]) {
        let mut bytes = std::mem::take(&mut self.rest);
        bytes.extend_from_slice(output);
        let mut at = 0;
        while let Some(start) = bytes[at..].iter().position(|&b| b == 0x1b) {
            let start = at + start;
            let Some(&kind) = bytes.get(start + 2) else {
                self.rest = bytes[start..].to_vec();
                return;
            };
            if bytes[start + 1] != b'[' || !b"?><".contains(&kind) {
                at = start + 1;
                continue;
            }
            let numbers = &bytes[start + 3..];
            let length = numbers
                .iter()
                .take(32)
                .position(|b| !b.is_ascii_digit() && *b != b';');
            let Some(length) = length else {
                if numbers.len() < 32 {
                    self.rest = bytes[start..].to_vec();
                    return;
                }
                at = start + 1;
                continue;
            };
            let sequence = &bytes[start..start + 4 + length];
            self.apply(kind, numbers[length], sequence);
            at = start + 4 + length;
        }
    }

    fn apply(&mut self, kind: u8, end: u8, sequence: &[u8]) {
        match (kind, end) {
            (b'?', b'h' | b'l') => {
                let name = &sequence[..sequence.len() - 1];
                self.on.retain(|on| &on[..on.len() - 1] != name);
                if end == b'h' {
                    self.on.push(sequence.to_vec());
                }
            }
            (b'>', b'u') => self.keyboard.push(sequence.to_vec()),
            (b'<', b'u') => drop(self.keyboard.pop()),
            _ => {}
        }
    }
}

#[derive(Default)]
struct Shown {
    bytes: Vec<u8>,
    /// How many bytes came before the first of `bytes`.
    gone: u64,
    modes: Modes,
    ended: Option<i32>,
}

impl Shown {
    fn add(&mut self, output: &[u8]) {
        self.modes.follow(output);
        self.bytes.extend_from_slice(output);
        if self.bytes.len() > 2 * KEPT {
            let cut = self.bytes.len() - KEPT;
            // From a new line on, no sequence is cut in half.
            let line = self.bytes[cut..].iter().position(|&b| b == b'\n');
            let cut = cut + line.map_or(0, |at| at + 1);
            self.bytes.drain(..cut);
            self.gone += cut as u64;
        }
    }

    /// What a terminal gets that has seen `seen` bytes, and how many it has seen then.
    fn since(&self, seen: u64) -> (Vec<u8>, u64) {
        let end = self.gone + self.bytes.len() as u64;
        if seen >= self.gone {
            let from = usize::try_from(seen - self.gone).unwrap_or(usize::MAX);
            return (self.bytes.get(from..).unwrap_or_default().to_vec(), end);
        }
        let mut all = self.modes.on.concat();
        all.extend(self.modes.keyboard.concat());
        all.extend_from_slice(&self.bytes);
        (all, end)
    }
}

pub(crate) struct Session {
    pub client: String,
    pub project: String,
    pub agent: String,
    /// Another one means that the owner started over.
    pub conversation: String,
    /// What its agent asks with.
    pub token: String,
    pty: Mutex<Pty>,
    writer: Mutex<PtyWriter>,
    shown: Mutex<Shown>,
    changed: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who a session belongs to.
pub(crate) struct Owner {
    pub client: String,
    pub project: String,
    pub agent: String,
    pub conversation: String,
    pub token: String,
}

impl Session {
    pub(crate) fn start(command: Command, owner: Owner) -> Result<Arc<Session>, String> {
        let failed = |e: g1::proc::Error| format!("It doesn't start: {e}");
        let size = PtySize {
            cols: 80,
            rows: 24,
            ..PtySize::default()
        };
        let mut pty = spawn_pty(command, size).map_err(failed)?;
        let mut reader = pty.take_reader().ok_or("It has no output.")?;
        let writer = pty.take_writer().ok_or("It has no input.")?;
        let session = Arc::new(Session {
            client: owner.client,
            project: owner.project,
            agent: owner.agent,
            conversation: owner.conversation,
            token: owner.token,
            pty: Mutex::new(pty),
            writer: Mutex::new(writer),
            shown: Mutex::default(),
            changed: Condvar::new(),
        });
        let reading = Arc::clone(&session);
        std::thread::spawn(move || {
            let mut bytes = vec![0; 64 << 10];
            while let Ok(read @ 1..) = reader.read(&mut bytes) {
                lock(&reading.shown).add(&bytes[..read]);
                reading.changed.notify_all();
            }
        });
        // The end of the output isn't the end of the program: a child of it can hold the terminal open.
        let watching = Arc::downgrade(&session);
        std::thread::spawn(move || {
            while let Some(session) = watching.upgrade() {
                let status = lock(&session.pty).try_wait();
                if let Ok(None) = status {
                    drop(session);
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
                // Its last words are still on the way.
                std::thread::sleep(Duration::from_millis(100));
                let code = status.ok().flatten().and_then(|status| status.code());
                lock(&session.shown).ended = Some(code.unwrap_or(1));
                session.changed.notify_all();
                return;
            }
        });
        Ok(session)
    }

    pub(crate) fn has_ended(&self) -> bool {
        lock(&self.shown).ended.is_some()
    }

    pub(crate) fn end(&self) {
        drop(lock(&self.pty).kill_tree());
    }

    fn resize(&self, columns: u16, rows: u16) {
        let size = PtySize {
            cols: columns.max(2),
            rows: rows.max(1),
            ..PtySize::default()
        };
        drop(lock(&self.pty).resize(size));
    }

    /// Shows the session on the other side of `call` until it ends or the call does.
    pub(crate) fn attach(self: &Arc<Self>, call: &Arc<Call>, columns: u16, rows: u16) {
        // A program draws itself again when its size changes.
        self.resize(columns, rows.saturating_sub(1));
        let (typing, input) = (Arc::clone(self), Arc::clone(call));
        std::thread::spawn(move || {
            while let Ok(Some(input)) = input.recv() {
                match input {
                    Input::Typed(bytes) => {
                        let mut writer = lock(&typing.writer);
                        drop(writer.write_all(&bytes).and_then(|()| writer.flush()));
                    }
                    Input::Size(columns, rows) => typing.resize(columns, rows),
                }
            }
            // Wakes the other thread to see that the call is over.
            typing.changed.notify_all();
        });
        let mut seen = 0;
        let mut live = false;
        loop {
            let (bytes, ended) = {
                let mut shown = lock(&self.shown);
                loop {
                    let (bytes, end) = shown.since(seen);
                    if !bytes.is_empty() || shown.ended.is_some() || !live {
                        seen = end;
                        break (bytes, shown.ended);
                    }
                    if call.is_cancelled() {
                        return;
                    }
                    let waited = self.changed.wait_timeout(shown, Duration::from_secs(5));
                    shown = waited.unwrap_or_else(PoisonError::into_inner).0;
                }
            };
            for chunk in bytes.chunks(crate::protocol::CHUNK) {
                if call.send(&Output::Shown(chunk.to_vec())).is_err() {
                    return;
                }
            }
            if !live {
                live = true;
                self.resize(columns, rows);
                if call.send(&Output::Live).is_err() {
                    return;
                }
            } else if let Some(code) = ended.filter(|_| bytes.is_empty()) {
                drop(call.reply(&Output::Ended(code)));
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_terminal_gets_the_modes_and_the_end_of_the_output() {
        let mut shown = Shown::default();
        shown.add(b"\x1b[?2004h\x1b[?1049h\x1b[?25l\x1b[>1u\x1b[?10");
        shown.add(b"04h\x1b[?25h\x1b[?1049l");
        assert_eq!(shown.since(0).0, shown.bytes, "all of it is there");
        let line = [b'x'; 99];
        for _ in 0..(3 * KEPT / 100) {
            shown.add(&line);
            shown.add(b"\n");
        }
        assert!(shown.bytes.len() <= 2 * KEPT && shown.gone > 0);
        let (late, end) = shown.since(0);
        let modes = b"\x1b[?2004h\x1b[?1004h\x1b[?25h\x1b[>1u";
        assert!(late.starts_with(modes));
        assert_eq!(late[modes.len()..][..100], [&line[..], b"\n"].concat());
        shown.add(b"more");
        assert_eq!(shown.since(end).0, b"more");
        shown.add(b"\x1b[<u");
        assert!(shown.modes.keyboard.is_empty());
    }
}

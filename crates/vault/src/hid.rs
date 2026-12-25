//! CTAPHID, how browsers talk to a security key: messages cut into reports of 64 bytes, each
//! program on a channel of its own. The key answers one request at a time.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const REPORT: usize = 64;
/// The longest message that fits the 128 parts there are numbers for.
pub(crate) const MESSAGE: usize = REPORT - 7 + 128 * (REPORT - 5);
const BROADCAST: u32 = u32::MAX;

const PING: u8 = 0x01;
const INIT: u8 = 0x06;
const CBOR: u8 = 0x10;
const CANCEL: u8 = 0x11;
const KEEPALIVE: u8 = 0x3b;
const ERROR: u8 = 0x3f;

const INVALID_COMMAND: u8 = 0x01;
const INVALID_LENGTH: u8 = 0x03;
const INVALID_PART: u8 = 0x04;
const BUSY: u8 = 0x06;
const INVALID_CHANNEL: u8 = 0x0b;

/// It speaks CTAP2 and not the older U2F.
const CAPABILITIES: u8 = 0x04 | 0x08;
/// Browsers give up on a key that says nothing for half a second.
const ALIVE: Duration = Duration::from_millis(100);
/// How long another program waits for the rest of a message.
const REST: Duration = Duration::from_millis(500);

/// How a request that is being answered stands.
#[derive(Debug, Clone, Default)]
pub(crate) struct Progress {
    cancelled: Arc<AtomicBool>,
    asking: Arc<AtomicBool>,
}

impl Progress {
    /// Whether the browser no longer wants an answer.
    pub(crate) fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Says whether the answer waits for the owner, which browsers show.
    pub(crate) fn asking(&self, asking: bool) {
        self.asking.store(asking, Ordering::Relaxed);
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// `message` cut into reports.
fn reports(channel: u32, command: u8, message: &[u8]) -> Vec<[u8; REPORT]> {
    let part = |head: &[u8], data: &[u8]| {
        let mut report = [0; REPORT];
        report[..4].copy_from_slice(&channel.to_be_bytes());
        report[4..4 + head.len()].copy_from_slice(head);
        report[4 + head.len()..][..data.len()].copy_from_slice(data);
        report
    };
    let (first, rest) = message.split_at(message.len().min(REPORT - 7));
    let [high, low] = (message.len() as u16).to_be_bytes();
    let mut reports = vec![part(&[command | 0x80, high, low], first)];
    let rest = rest.chunks(REPORT - 5).zip(0..);
    reports.extend(rest.map(|(data, number)| part(&[number], data)));
    reports
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The writing side, and the request that is being answered.
struct Out {
    stream: UnixStream,
    current: Option<(u32, Progress)>,
}

impl Out {
    fn send(&mut self, channel: u32, command: u8, message: &[u8]) {
        for report in reports(channel, command, message) {
            // The reading side notices that the connection is gone.
            drop(self.stream.write_all(&report));
        }
    }
}

/// A message of which parts are missing.
struct Partial {
    channel: u32,
    command: u8,
    length: usize,
    data: Vec<u8>,
    parts: u8,
    since: Instant,
}

/// Answers what comes over `stream` with `answer`, until it ends.
pub(crate) fn serve(
    mut stream: UnixStream,
    answer: impl Fn(&[u8], &Progress) -> Vec<u8> + Send + Sync + 'static,
) -> std::io::Result<()> {
    let answer = Arc::new(answer);
    let out = Arc::new(Mutex::new(Out {
        stream: stream.try_clone()?,
        current: None,
    }));
    let mut channels = 0;
    let mut partial: Option<Partial> = None;
    let mut report = [0; REPORT];
    while stream.read_exact(&mut report).is_ok() {
        let channel = u32::from_be_bytes([report[0], report[1], report[2], report[3]]);
        let error = |code: u8| guard(&out).send(channel, ERROR, &[code]);
        let message = if report[4] & 0x80 == 0 {
            // Parts that belong to nothing are ignored, as the specification wants.
            let Some(mut message) = partial.take_if(|p| p.channel == channel) else {
                continue;
            };
            if report[4] != message.parts {
                error(INVALID_PART);
                continue;
            }
            message.parts += 1;
            message.data.extend(&report[5..]);
            message
        } else {
            let command = report[4] & 0x7f;
            let known = (1..=channels).contains(&channel);
            if !known && !(channel == BROADCAST && command == INIT) {
                error(INVALID_CHANNEL);
                continue;
            }
            let length = usize::from(u16::from_be_bytes([report[5], report[6]]));
            if length > MESSAGE {
                error(INVALID_LENGTH);
                continue;
            }
            let other = partial.as_ref().is_some_and(|p| p.channel != channel);
            if other && partial.as_ref().is_some_and(|p| p.since.elapsed() < REST) {
                error(BUSY);
                continue;
            }
            Partial {
                channel,
                command,
                length,
                data: report[7..].to_vec(),
                parts: 0,
                since: Instant::now(),
            }
        };
        if message.data.len() < message.length {
            partial = Some(message);
            continue;
        }
        partial = None;
        let data = &message.data[..message.length];
        match message.command {
            INIT if data.len() == 8 => {
                let mut out = guard(&out);
                // On a channel that is in use it means to start over.
                if let Some((current, progress)) = &out.current
                    && *current == channel
                {
                    progress.cancel();
                }
                let given = if channel == BROADCAST {
                    channels += 1;
                    channels
                } else {
                    channel
                };
                let mut hello = data.to_vec();
                hello.extend(given.to_be_bytes());
                // The version of the protocol, and of the device.
                hello.extend([2, 1, 0, 0, CAPABILITIES]);
                out.send(channel, INIT, &hello);
            }
            INIT => error(INVALID_LENGTH),
            PING => guard(&out).send(channel, PING, data),
            CANCEL => {
                if let Some((current, progress)) = &guard(&out).current
                    && *current == channel
                {
                    progress.cancel();
                }
            }
            CBOR if data.is_empty() => error(INVALID_LENGTH),
            CBOR => {
                let progress = Progress::default();
                {
                    let mut out = guard(&out);
                    if out.current.is_some() {
                        out.send(channel, ERROR, &[BUSY]);
                        continue;
                    }
                    out.current = Some((channel, progress.clone()));
                }
                let (answer, out, data) = (Arc::clone(&answer), Arc::clone(&out), data.to_vec());
                std::thread::spawn(move || {
                    work(&out, channel, &progress, move |progress| {
                        answer(&data, progress)
                    });
                });
            }
            _ => error(INVALID_COMMAND),
        }
    }
    if let Some((_, progress)) = &guard(&out).current {
        progress.cancel();
    }
    Ok(())
}

/// Has a thread make the answer, and says that the key is alive until it is there.
fn work(
    out: &Mutex<Out>,
    channel: u32,
    progress: &Progress,
    answer: impl FnOnce(&Progress) -> Vec<u8> + Send + 'static,
) {
    let (send, receive) = mpsc::channel();
    let shared = progress.clone();
    std::thread::spawn(move || drop(send.send(answer(&shared))));
    loop {
        match receive.recv_timeout(ALIVE) {
            Err(RecvTimeoutError::Timeout) => {
                let status = 1 + u8::from(progress.asking.load(Ordering::Relaxed));
                guard(out).send(channel, KEEPALIVE, &[status]);
            }
            answer => {
                let mut out = guard(out);
                out.current = None;
                // CTAP2_ERR_OTHER, if the thread died.
                out.send(channel, CBOR, &answer.unwrap_or_else(|_| vec![0x7f]));
                return;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A browser's side of the connection.
    pub(crate) struct Browser {
        pub(crate) stream: UnixStream,
        pub(crate) channel: u32,
    }

    impl Browser {
        pub(crate) fn new(stream: UnixStream) -> Browser {
            let limit = Some(Duration::from_secs(20));
            stream.set_read_timeout(limit).expect("a timeout");
            let mut browser = Browser {
                stream,
                channel: BROADCAST,
            };
            browser.send(INIT, &[5; 8]);
            let (command, hello) = browser.receive();
            assert_eq!((command, &hello[..8], hello.len()), (INIT, &[5; 8][..], 17));
            browser.channel = u32::from_be_bytes(hello[8..12].try_into().expect("four"));
            browser
        }

        pub(crate) fn send(&mut self, command: u8, message: &[u8]) {
            for report in reports(self.channel, command, message) {
                self.stream.write_all(&report).expect("sent");
            }
        }

        pub(crate) fn receive(&mut self) -> (u8, Vec<u8>) {
            let mut report = [0; REPORT];
            self.stream.read_exact(&mut report).expect("a report");
            assert_eq!(report[..4], self.channel.to_be_bytes());
            let command = report[4] & 0x7f;
            let length = usize::from(u16::from_be_bytes([report[5], report[6]]));
            let mut message = report[7..].to_vec();
            while message.len() < length {
                self.stream.read_exact(&mut report).expect("a report");
                message.extend(&report[5..]);
            }
            message.truncate(length);
            (command, message)
        }

        /// The answer to a request, past the signs of life.
        pub(crate) fn ask(&mut self, request: &[u8]) -> Vec<u8> {
            self.send(CBOR, request);
            loop {
                match self.receive() {
                    (KEEPALIVE, _) => {}
                    (CBOR, answer) => return answer,
                    other => panic!("{other:?}"),
                }
            }
        }
    }

    fn key(answer: impl Fn(&[u8], &Progress) -> Vec<u8> + Send + Sync + 'static) -> UnixStream {
        let (ours, theirs) = UnixStream::pair().expect("a pair");
        std::thread::spawn(move || serve(ours, answer));
        theirs
    }

    #[test]
    fn long_messages_go_both_ways() {
        let mut browser = Browser::new(key(|request, _| request.iter().rev().copied().collect()));
        for length in [1, 57, 58, 116, 117, MESSAGE] {
            let message: Vec<u8> = (0..length).map(|n| n as u8).collect();
            let back: Vec<u8> = message.iter().rev().copied().collect();
            assert_eq!(browser.ask(&message), back, "{length}");
            browser.send(PING, &message);
            assert_eq!(browser.receive(), (PING, message));
        }
    }

    #[test]
    fn a_request_can_be_cancelled_and_others_wait() {
        let mut one = Browser::new(key(|_, progress| {
            progress.asking(true);
            while !progress.cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            vec![0x2d]
        }));
        let first = one.channel;
        one.send(CBOR, &[1]);
        assert_eq!(one.receive(), (KEEPALIVE, vec![2]));
        one.channel = BROADCAST;
        one.send(INIT, &[0; 8]);
        // A sign of life for the first program can come in between.
        let mut report = [0; REPORT];
        while report[4] != INIT | 0x80 {
            one.stream.read_exact(&mut report).expect("a report");
        }
        let second = u32::from_be_bytes(report[15..19].try_into().expect("four"));
        assert_ne!(first, second);
        one.channel = second;
        one.send(CBOR, &[1]);
        while report[4] != ERROR | 0x80 {
            one.stream.read_exact(&mut report).expect("a report");
        }
        assert_eq!((report[3], report[7]), (second as u8, BUSY));
        // Only the program that asked can cancel.
        one.send(CANCEL, &[]);
        one.channel = first;
        assert_eq!(one.receive(), (KEEPALIVE, vec![2]));
        one.send(CANCEL, &[]);
        while report[4] != CBOR | 0x80 {
            one.stream.read_exact(&mut report).expect("a report");
        }
        assert_eq!((report[3], report[7]), (first as u8, 0x2d));
    }

    #[test]
    fn nonsense_is_refused() {
        let mut browser = Browser::new(key(|_, _| vec![0]));
        browser.send(0x03, &[1]);
        assert_eq!(browser.receive(), (ERROR, vec![INVALID_COMMAND]));
        browser.send(CBOR, &[]);
        assert_eq!(browser.receive(), (ERROR, vec![INVALID_LENGTH]));
        let good = browser.channel;
        for channel in [0, 77, BROADCAST] {
            browser.channel = channel;
            browser.send(CBOR, &[4]);
            assert_eq!(browser.receive(), (ERROR, vec![INVALID_CHANNEL]));
        }
        browser.channel = good;
        let mut parts = reports(good, PING, &[1; 200]);
        parts.swap(1, 2);
        for part in &parts[..2] {
            browser.stream.write_all(part).expect("sent");
        }
        assert_eq!(browser.receive(), (ERROR, vec![INVALID_PART]));
        assert_eq!(browser.ask(&[4]), [0]);
    }
}

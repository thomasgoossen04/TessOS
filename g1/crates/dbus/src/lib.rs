//! Blocking D-Bus calls, services and signals on a local bus.
//! See `docs/dbus/index.md` for message types and service dispatch.

mod sys;
mod transport;
mod value;
mod wire;

use std::{
    collections::VecDeque,
    io::Write,
    time::{Duration, Instant},
};
pub use value::Value;
use wire::Header;

g1_core::error! {
    pub enum Error {
        Io { source: std::io::Error } => "D-Bus I/O failed: {source}",
        Address => "missing or unsupported D-Bus address",
        Authentication => "D-Bus authentication failed",
        Invalid => "invalid or unsupported D-Bus message",
        Timeout => "D-Bus receive timed out",
        NameTaken { name: String } => "D-Bus name is taken: {name}",
        Remote { name: String, message: String } => "{name}: {message}",
        QueueFull => "too many queued D-Bus messages",
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Call = 1,
    Return = 2,
    Error = 3,
    Signal = 4,
}

#[derive(Debug)]
pub struct Message {
    pub kind: Kind,
    pub sender: String,
    pub destination: String,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub body: Vec<Value>,
    pub no_reply: bool,
    serial: u32,
    reply_serial: u32,
    error: String,
}

pub struct Connection {
    socket: sys::Stream,
    frame: transport::Frame,
    name: String,
    serial: u32,
    pending: VecDeque<Message>,
    pub call_timeout: Duration,
}

const BUS: &str = "org.freedesktop.DBus";

impl Connection {
    pub fn session() -> Result<Self> {
        if let Ok(address) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
            return Self::connect(&address);
        }
        let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| Error::Address)?;
        Self::from_socket(transport::authenticate(
            "path",
            format!("{dir}/bus").as_bytes(),
        )?)
    }

    pub fn system() -> Result<Self> {
        Self::connect(
            &std::env::var("DBUS_SYSTEM_BUS_ADDRESS")
                .unwrap_or_else(|_| "unix:path=/run/dbus/system_bus_socket".into()),
        )
    }

    pub fn connect(address: &str) -> Result<Self> {
        Self::from_socket(transport::open(address)?)
    }

    fn from_socket(socket: sys::Stream) -> Result<Self> {
        let mut bus = Self {
            socket,
            frame: Default::default(),
            name: String::new(),
            serial: 0,
            pending: VecDeque::new(),
            call_timeout: transport::TIMEOUT,
        };
        let hello = bus.driver("Hello", &[])?;
        let [Value::String(name)] = hello.as_slice() else {
            return Err(Error::Invalid);
        };
        bus.name = name.clone();
        Ok(bus)
    }

    pub fn unique_name(&self) -> &str {
        &self.name
    }

    fn driver(&mut self, member: &str, body: &[Value]) -> Result<Vec<Value>> {
        self.call(BUS, "/org/freedesktop/DBus", BUS, member, body)
    }

    /// Take the name immediately or fail without entering the bus queue.
    pub fn request_name(&mut self, name: &str) -> Result<()> {
        match self
            .driver("RequestName", &[Value::String(name.into()), Value::U32(4)])?
            .as_slice()
        {
            [Value::U32(1 | 4)] => Ok(()),
            [Value::U32(2 | 3)] => Err(Error::NameTaken { name: name.into() }),
            _ => Err(Error::Invalid),
        }
    }

    pub fn add_match(&mut self, rule: &str) -> Result<()> {
        self.driver("AddMatch", &[Value::String(rule.into())])?;
        Ok(())
    }

    fn send(&mut self, kind: Kind, header: Header<'_>, body: &[Value]) -> Result<u32> {
        self.serial = self.serial.wrapping_add(1).max(1);
        let bytes = wire::encode(kind, self.serial, header, body)?;
        self.socket.write_all(&bytes)?;
        Ok(self.serial)
    }

    fn read(&mut self, deadline: Option<Instant>) -> Result<Message> {
        wire::decode(&self.frame.read(&mut self.socket, deadline)?)
    }

    pub fn call(
        &mut self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        body: &[Value],
    ) -> Result<Vec<Value>> {
        if destination.is_empty() || path.is_empty() || member.is_empty() {
            return Err(Error::Invalid);
        }
        let serial = self.send(
            Kind::Call,
            Header {
                destination,
                path,
                interface,
                member,
                ..Default::default()
            },
            body,
        )?;
        let end = Instant::now().checked_add(self.call_timeout);
        loop {
            let msg = self.read(end)?;
            match msg.kind {
                Kind::Call | Kind::Signal => {
                    if self.pending.len() >= 1024 {
                        return Err(Error::QueueFull);
                    }
                    self.pending.push_back(msg);
                }
                Kind::Return | Kind::Error if msg.reply_serial != serial => continue,
                Kind::Return => return Ok(msg.body),
                Kind::Error => {
                    return Err(Error::Remote {
                        name: msg.error,
                        message: match msg.body.into_iter().next() {
                            Some(Value::String(s)) => s,
                            _ => String::new(),
                        },
                    });
                }
            }
        }
    }

    /// Wait for a call or signal. Replies to expired calls are discarded.
    pub fn receive(&mut self) -> Result<Message> {
        self.next_message(None)
    }

    pub fn receive_timeout(&mut self, timeout: Duration) -> Result<Message> {
        self.next_message(Instant::now().checked_add(timeout))
    }

    fn next_message(&mut self, end: Option<Instant>) -> Result<Message> {
        if let Some(msg) = self.pending.pop_front() {
            return Ok(msg);
        }
        loop {
            let msg = self.read(end)?;
            if matches!(msg.kind, Kind::Call | Kind::Signal) {
                return Ok(msg);
            }
        }
    }

    pub fn reply(&mut self, call: &Message, body: &[Value]) -> Result<()> {
        self.respond(call, "", body)
    }

    pub fn reply_error(&mut self, call: &Message, name: &str, message: &str) -> Result<()> {
        if name.is_empty() {
            return Err(Error::Invalid);
        }
        self.respond(call, name, &[Value::String(message.into())])
    }

    fn respond(&mut self, call: &Message, error: &str, body: &[Value]) -> Result<()> {
        if call.kind != Kind::Call || call.sender.is_empty() {
            return Err(Error::Invalid);
        }
        if !call.no_reply {
            let kind = if error.is_empty() {
                Kind::Return
            } else {
                Kind::Error
            };
            self.send(
                kind,
                Header {
                    destination: &call.sender,
                    reply: call.serial,
                    error,
                    ..Default::default()
                },
                body,
            )?;
        }
        Ok(())
    }

    pub fn signal(
        &mut self,
        path: &str,
        interface: &str,
        member: &str,
        body: &[Value],
    ) -> Result<()> {
        if path.is_empty() || interface.is_empty() || member.is_empty() {
            return Err(Error::Invalid);
        }
        self.send(
            Kind::Signal,
            Header {
                path,
                interface,
                member,
                ..Default::default()
            },
            body,
        )?;
        Ok(())
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/dbus/index.md")]
struct Docs;

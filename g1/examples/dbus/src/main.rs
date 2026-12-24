//! Own a session bus name and call its echo method from a second connection.
#![allow(clippy::print_stdout)]

use g1::dbus::{Connection, Kind, Result, Value};
use std::time::Duration;

const INTERFACE: &str = "org.example.Echo";
const PATH: &str = "/org/example/Echo";

fn main() -> Result<()> {
    let name = format!("org.example.Echo.p{}", std::process::id());
    let mut service = Connection::session()?;
    service.request_name(&name)?;
    let mut client = Connection::session()?;
    let server = std::thread::spawn(move || -> Result<()> {
        loop {
            let call = service.receive_timeout(Duration::from_secs(5))?;
            if call.kind != Kind::Call {
                continue;
            }
            if call.path == PATH && call.interface == INTERFACE && call.member == "Echo" {
                service.signal(PATH, INTERFACE, "Echoed", &call.body)?;
                return service.reply(&call, &call.body);
            }
            service.reply_error(
                &call,
                "org.freedesktop.DBus.Error.UnknownMethod",
                "unknown method",
            )?;
        }
    });
    let reply = client.call(
        &name,
        PATH,
        INTERFACE,
        "Echo",
        &[Value::String("hello".into())],
    )?;
    println!("{reply:?}");
    server.join().expect("echo thread panicked")
}

//! Exercise both sides on an isolated bus, including a client from GLib.

use g1_dbus::{Connection, Error, Kind, Message, Value};
use std::{process::Command, time::Duration};

const NAME: &str = "org.example.Test";
const WAIT: Duration = Duration::from_secs(5);

fn next(bus: &mut Connection, kind: Kind) -> Message {
    loop {
        let msg = bus.receive_timeout(WAIT).expect("incoming message");
        if msg.kind == kind && msg.interface == NAME {
            return msg;
        }
        if msg.kind == Kind::Call {
            bus.reply_error(
                &msg,
                "org.freedesktop.DBus.Error.UnknownMethod",
                "unknown method",
            )
            .expect("error reply");
        }
    }
}

#[test]
fn private_bus() {
    if std::env::var_os("G1_DBUS_TEST_CHILD").is_none() {
        let result = Command::new("dbus-run-session")
            .arg("--")
            .arg(std::env::current_exe().expect("test path"))
            .args(["--exact", "private_bus", "--nocapture"])
            .env("G1_DBUS_TEST_CHILD", "1")
            .status();
        if matches!(&result,Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
            return;
        }
        assert!(result.expect("dbus-run-session").success());
        return;
    }
    let mut server = Connection::session().expect("service");
    server.request_name(NAME).expect("own name");
    let mut client = Connection::session().expect("client");
    assert_ne!(server.unique_name(), client.unique_name());
    assert!(matches!(
        client.request_name(NAME),
        Err(Error::NameTaken { .. })
    ));
    client
        .add_match("type='signal',interface='org.example.Test'")
        .expect("match");
    client.call_timeout = WAIT;
    let thread = std::thread::spawn(move || {
        let call = next(&mut server, Kind::Call);
        assert_eq!(call.member, "Echo");
        server
            .signal("/", NAME, "Changed", &call.body)
            .expect("signal");
        server.reply(&call, &call.body).expect("return");
        let call = next(&mut server, Kind::Call);
        server
            .reply_error(&call, "org.example.Denied", "denied")
            .expect("error");
        server
    });
    let args = [Value::Array(
        "{sv}".into(),
        vec![Value::Entry(Box::new((
            Value::String("icon".into()),
            Value::Variant(Box::new(Value::Struct(vec![
                Value::I32(1),
                Value::I32(1),
                Value::Bytes(vec![255; 4]),
            ]))),
        )))],
    )];
    assert_eq!(
        client.call(NAME, "/", NAME, "Echo", &args).expect("reply"),
        args
    );
    let signal = next(&mut client, Kind::Signal);
    assert_eq!(signal.member, "Changed");
    assert_eq!(signal.body, args);
    assert!(
        matches!(client.call(NAME,"/",NAME,"Fail",&[]),Err(Error::Remote{name,message}) if name=="org.example.Denied" && message=="denied")
    );
    let mut server = thread.join().expect("service thread");
    assert!(matches!(
        client.receive_timeout(Duration::from_millis(10)),
        Err(Error::Timeout)
    ));
    let child = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            NAME,
            "--object-path",
            "/",
            "--method",
            "org.example.Test.Echo",
            "hello",
        ])
        .stdout(std::process::Stdio::piped())
        .spawn();
    if matches!(&child,Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
        return;
    }
    let child = child.expect("gdbus");
    let call = next(&mut server, Kind::Call);
    assert_eq!(call.body, [Value::String("hello".into())]);
    server.reply(&call, &call.body).expect("GLib reply");
    let output = child.wait_with_output().expect("GLib output");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"('hello',)\n");
}

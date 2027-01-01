//! Notification service and the desktop's private controls on the session bus.

use crate::open;
use crate::state::{Notice, Osd, Panel, State};
use g1::dbus::{Connection, Error, Kind, Result, Value};
use g1::uic::tr;
use std::time::Instant;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const CONTROL: &str = "org.tessos.Notifications";

pub(crate) fn control(member: &str, body: &[Value]) -> Result<()> {
    Connection::session()?.call(NAME, PATH, CONTROL, member, body)?;
    Ok(())
}

/// Shows a warning about the battery in place of the notification `id`, 0 for none, and gives the
/// new one's id. An urgent one stays until closed, also with Do not disturb on.
pub(crate) fn battery(id: u32, summary: &str, body: &str, urgent: bool) -> Result<u32> {
    let args = [
        Value::U32(id),
        Value::String(summary.into()),
        Value::String(body.into()),
        Value::Bool(urgent),
    ];
    let reply = Connection::session()?.call(NAME, PATH, CONTROL, "Battery", &args)?;
    Ok(match reply.as_slice() {
        [Value::U32(id)] => *id,
        _ => 0,
    })
}

pub(crate) fn withdraw(id: u32) -> Result<()> {
    Connection::session()?.call(NAME, PATH, NAME, "CloseNotification", &[Value::U32(id)])?;
    Ok(())
}

fn transient(hints: &[Value]) -> bool {
    hints.iter().any(|entry| {
        let Value::Entry(pair) = entry else {return false};
        matches!(&**pair, (Value::String(key), Value::Variant(v)) if key == "transient" && matches!(**v, Value::Bool(true) | Value::I32(1)))
    })
}

fn hint<'a>(hints: &'a [Value], name: &str) -> Option<&'a Value> {
    hints.iter().find_map(|entry| {
        let Value::Entry(pair) = entry else {
            return None;
        };
        match &**pair {
            (Value::String(key), Value::Variant(value)) if key == name => Some(&**value),
            _ => None,
        }
    })
}

/// Actions are pairs of a key and its label; a click on the notification asks for `default`.
fn has_default(actions: &[Value]) -> bool {
    let default = Value::String("default".into());
    actions.iter().step_by(2).any(|key| *key == default)
}

/// A click: the program is told of its default action, and its window comes to the front, which
/// it can't ask for itself without an activation token.
fn activate(bus: &mut Connection, state: &mut State, id: u32) -> Result<()> {
    let Some(notice) = state.activate(id) else {
        return Ok(());
    };
    if notice.clickable_action {
        let args = [Value::U32(id), Value::String("default".into())];
        bus.signal(PATH, NAME, "ActionInvoked", &args)?;
    }
    let mut program = notice.program;
    if program.pid.is_none() {
        // Fails once the sender is gone.
        let asked = bus.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetConnectionUnixProcessID",
            &[Value::String(notice.sender)],
        );
        program.pid = match asked.as_deref() {
            Ok([Value::U32(pid)]) => Some((*pid).into()),
            _ => None,
        };
    }
    std::thread::spawn(move || open::go_to(&program));
    Ok(())
}

fn dispatch(
    state: &mut State,
    interface: &str,
    member: &str,
    body: &[Value],
) -> std::result::Result<Vec<Value>, &'static str> {
    use Value::{Array, I32, String as Text, U32};
    let now = Instant::now();
    match (interface, member, body) {
        (NAME, "GetServerInformation", []) => {
            return Ok(["TessOS", "TessOS", env!("CARGO_PKG_VERSION"), "1.2"]
                .map(|s| Text(s.into()))
                .into());
        }
        (NAME, "GetCapabilities", []) => {
            let can = ["actions", "body"].map(|s| Text(s.into()));
            return Ok(vec![Array("s".into(), can.into())]);
        }
        (
            NAME,
            "Notify",
            [
                Text(app),
                U32(id),
                Text(_),
                Text(summary),
                Text(body),
                Array(actions, list),
                Array(dict, hints),
                I32(timeout),
            ],
        ) if actions == "s" && dict == "{sv}" => {
            let mut notice = Notice::new(*id, app, summary, body, transient(hints), *timeout, now);
            notice.clickable_action = has_default(list);
            if let Some(Value::I64(pid)) = hint(hints, "sender-pid") {
                notice.program.pid = Some(*pid);
            }
            if let Some(Text(entry)) = hint(hints, "desktop-entry") {
                notice.program.entry = entry.clone();
            }
            return Ok(vec![U32(state.notify(notice))]);
        }
        (NAME, "CloseNotification", [U32(id)]) => {
            if !state.close(*id, 3) {
                return Err("InvalidArgs");
            }
        }
        ("org.freedesktop.DBus.Introspectable", "Introspect", []) => {
            return Ok(vec![Text(include_str!("notifications.xml").into())]);
        }
        ("org.freedesktop.DBus.Peer", "Ping", []) => {}
        (CONTROL, "Battery", [U32(id), Text(summary), Text(body), Value::Bool(urgent)]) => {
            let timeout = if *urgent { 0 } else { 10_000 };
            let mut notice = Notice::new(*id, &tr!("Battery"), summary, body, false, timeout, now);
            notice.urgent = *urgent;
            return Ok(vec![U32(state.notify(notice))]);
        }
        (CONTROL, "History", []) => {
            state.history = !state.history;
            state.dismiss_all();
        }
        (CONTROL, "Quiet", []) => {
            let on = !state.quiet;
            state.set_quiet(on);
        }
        (CONTROL, "SetQuiet", [Value::Bool(on)]) => state.set_quiet(*on),
        (CONTROL, "IsQuiet", []) => return Ok(vec![Value::Bool(state.quiet)]),
        (CONTROL, "Clear", []) => state.clear(),
        (CONTROL, "Dismiss", [U32(id)]) => {
            state.close(*id, 2);
        }
        (CONTROL, "Display", [Text(kind), Text(text), I32(percent)]) => {
            state.display(
                Osd {
                    kind: kind.chars().take(20).collect(),
                    text: text.chars().take(150).collect(),
                    percent: u32::try_from(*percent).ok(),
                },
                now,
            );
        }
        (NAME, "GetCapabilities" | "GetServerInformation" | "Notify" | "CloseNotification", _) => {
            return Err("InvalidArgs");
        }
        _ => return Err("UnknownMethod"),
    }
    Ok(Vec::new())
}

pub(crate) fn serve(mut bus: Connection, mut publish: impl FnMut(Option<Panel>)) -> Result<()> {
    let mut state = State::default();
    loop {
        state.expire(Instant::now());
        for (id, reason) in state.closed.drain(..) {
            bus.signal(
                PATH,
                NAME,
                "NotificationClosed",
                &[Value::U32(id), Value::U32(reason)],
            )?;
        }
        publish(state.panel());
        let msg = match state.deadline() {
            Some(end) => match bus.receive_timeout(end.saturating_duration_since(Instant::now())) {
                Err(Error::Timeout) => continue,
                result => result?,
            },
            None => bus.receive()?,
        };
        if msg.kind != Kind::Call {
            continue;
        }
        if msg.path == PATH
            && msg.interface == CONTROL
            && msg.member == "Activate"
            && let [Value::U32(id)] = msg.body[..]
        {
            activate(&mut bus, &mut state, id)?;
            bus.reply(&msg, &[])?;
            continue;
        }
        let result = if msg.path == PATH {
            dispatch(&mut state, &msg.interface, &msg.member, &msg.body)
        } else {
            Err("UnknownObject")
        };
        match result {
            Ok(reply) => {
                if msg.member == "Notify"
                    && let [Value::U32(id)] = reply[..]
                {
                    state.sent_by(id, &msg.sender);
                }
                bus.reply(&msg, &reply)?;
            }
            Err(name) => {
                bus.reply_error(&msg, &format!("org.freedesktop.DBus.Error.{name}"), name)?
            }
        }
    }
}

pub(crate) fn connect() -> Result<Connection> {
    let mut bus = Connection::session()?;
    bus.request_name(NAME)?;
    Ok(bus)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, sync::mpsc, time::Duration};

    #[test]
    fn rejects_bad_signatures_and_ignores_unknown_methods() {
        let mut state = State::default();
        assert_eq!(
            dispatch(&mut state, NAME, "Notify", &[]),
            Err("InvalidArgs")
        );
        assert_eq!(
            dispatch(&mut state, NAME, "Quiet", &[]),
            Err("UnknownMethod")
        );
        assert!(!state.quiet);
    }

    #[test]
    fn do_not_disturb_is_set_and_read() {
        let mut state = State::default();
        let quiet = |state: &mut State| dispatch(state, CONTROL, "IsQuiet", &[]);
        assert_eq!(quiet(&mut state), Ok(vec![Value::Bool(false)]));
        for _ in 0..2 {
            dispatch(&mut state, CONTROL, "SetQuiet", &[Value::Bool(true)]).expect("set");
            assert_eq!(quiet(&mut state), Ok(vec![Value::Bool(true)]));
        }
        let text = |s: &str| Value::String(s.into());
        let warning = |urgent| [Value::U32(0), text("Low"), text(""), Value::Bool(urgent)];
        dispatch(&mut state, CONTROL, "Battery", &warning(false)).expect("low");
        assert!(state.panel().is_none());
        dispatch(&mut state, CONTROL, "Battery", &warning(true)).expect("empty");
        assert!(matches!(state.panel(), Some(Panel::Popup(n)) if n.urgent));
        dispatch(&mut state, CONTROL, "Quiet", &[]).expect("toggle");
        assert_eq!(quiet(&mut state), Ok(vec![Value::Bool(false)]));
    }

    #[test]
    fn only_a_default_action_answers_a_click() {
        let keys = |keys: &[&str]| {
            let list: Vec<_> = keys.iter().map(|k| Value::String((*k).into())).collect();
            has_default(&list)
        };
        assert!(keys(&["reply", "Reply", "default", "Open"]));
        // A label is not a key.
        assert!(!keys(&["reply", "default"]));
        assert!(!keys(&[]));
    }

    #[test]
    #[ignore = "requires dbus-run-session"]
    fn a_click_on_private_bus() {
        if std::env::var_os("TESS_TEST_PRIVATE_BUS").is_none() {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("tess-click-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("folder");
            let asked = dir.join("asked");
            let script = format!(
                "#!/bin/sh\necho \"$@\" >> '{}'\n\
                 echo '[{{\"address\":\"0xabc\",\"class\":\"mail\"}}]'\n",
                asked.display()
            );
            let hyprctl = dir.join("hyprctl");
            std::fs::write(&hyprctl, script).expect("script");
            std::fs::set_permissions(&hyprctl, std::fs::Permissions::from_mode(0o755))
                .expect("mode");
            let path = std::env::var("PATH").expect("PATH");
            let status = Command::new("dbus-run-session")
                .arg("--")
                .arg(std::env::current_exe().expect("test binary"))
                .args(["--ignored", "--exact", "bus::tests::a_click_on_private_bus"])
                .env("TESS_TEST_PRIVATE_BUS", "1")
                .env("PATH", format!("{}:{path}", dir.display()))
                .status()
                .expect("session");
            assert!(status.success());
            let asked = std::fs::read_to_string(asked).expect("hyprctl");
            assert!(asked.contains("address:0xabc"), "{asked}");
            std::fs::remove_dir_all(dir).expect("remove");
            return;
        }
        let connection = connect().expect("own name");
        std::thread::spawn(move || serve(connection, |_| {}).expect("serve"));
        let mut client = Connection::session().expect("client");
        client
            .add_match("type='signal',interface='org.freedesktop.Notifications'")
            .expect("match");
        let text = |s: &str| Value::String(s.into());
        let list = |of: &str, items| Value::Array(of.into(), items);
        let args = [
            text("Mail"),
            Value::U32(0),
            text(""),
            text("New message"),
            text(""),
            list("s", vec![text("default"), text("Open")]),
            list("{sv}", Vec::new()),
            Value::I32(0),
        ];
        let reply = client
            .call(NAME, PATH, NAME, "Notify", &args)
            .expect("notify");
        let [Value::U32(id)] = reply[..] else {
            panic!("{reply:?}");
        };
        control("Activate", &[Value::U32(id)]).expect("click");
        let mut next = || loop {
            let msg = client
                .receive_timeout(Duration::from_secs(2))
                .expect("signal");
            if msg.interface == NAME {
                break (msg.member, msg.body);
            }
        };
        let invoked = (
            "ActionInvoked".to_owned(),
            vec![Value::U32(id), text("default")],
        );
        assert_eq!(next(), invoked);
        let closed = vec![Value::U32(id), Value::U32(2)];
        assert_eq!(next(), ("NotificationClosed".to_owned(), closed));
        // The window is looked up on a thread.
        std::thread::sleep(Duration::from_millis(500));
    }

    #[test]
    #[ignore = "requires dbus-run-session and notify-send"]
    fn notify_send_on_private_bus() {
        if std::env::var_os("TESS_TEST_PRIVATE_BUS").is_none() {
            let status = Command::new("dbus-run-session")
                .arg("--")
                .arg(std::env::current_exe().expect("test binary"))
                .args([
                    "--ignored",
                    "--exact",
                    "bus::tests::notify_send_on_private_bus",
                ])
                .env("TESS_TEST_PRIVATE_BUS", "1")
                .status()
                .expect("session");
            assert!(status.success());
            return;
        }
        let connection = connect().expect("own name");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            serve(connection, |panel| {
                let _ = tx.send(panel);
            })
            .expect("serve");
        });
        let result = Command::new("notify-send")
            .args(["-p", "-t", "0", "Private test", "Hello"])
            .output()
            .expect("notify-send");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let id = String::from_utf8(result.stdout)
            .expect("stdout")
            .trim()
            .parse::<u32>()
            .expect("id");
        let popup = loop {
            if let Some(Panel::Popup(n)) = rx.recv_timeout(Duration::from_secs(2)).expect("popup") {
                break n;
            }
        };
        assert_eq!(popup.id, id);
        assert_eq!(popup.summary, "Private test");
        assert_eq!(popup.body, "Hello");
        let mut client = Connection::session().expect("client");
        client.add_match("type='signal',interface='org.freedesktop.Notifications',member='NotificationClosed'").expect("match");
        client
            .call(NAME, PATH, NAME, "CloseNotification", &[Value::U32(id)])
            .expect("close");
        loop {
            let msg = client
                .receive_timeout(Duration::from_secs(2))
                .expect("signal");
            if msg.member == "NotificationClosed" {
                assert_eq!(msg.body, [Value::U32(id), Value::U32(3)]);
                break;
            }
        }
        let result = Command::new("notify-send")
            .args(["-t", "100", "-e", "Transient"])
            .status()
            .expect("notify-send");
        assert!(result.success());
        loop {
            let msg = client
                .receive_timeout(Duration::from_secs(2))
                .expect("expiry");
            if msg.member == "NotificationClosed" {
                assert!(matches!(
                    msg.body.as_slice(),
                    [Value::U32(_), Value::U32(1)]
                ));
                break;
            }
        }
        control("Quiet", &[]).expect("quiet");
        control("History", &[]).expect("history");
        loop {
            if let Some(Panel::History(items, quiet)) =
                rx.recv_timeout(Duration::from_secs(2)).expect("history")
            {
                assert!(items.is_empty() && quiet);
                break;
            }
        }
    }
}

//! Do not disturb, which `tess-notifications` holds for the session. Its calls block, so apps make
//! them off their UI thread.

use crate::props::said;
use g1::dbus::{Connection, Value};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const CONTROL: &str = "org.tessos.Notifications";

fn call(member: &str, body: &[Value]) -> Result<Vec<Value>, String> {
    Connection::session()
        .and_then(|mut bus| bus.call(NAME, PATH, CONTROL, member, body))
        .map_err(|e| said(&e))
}

pub fn read() -> Result<bool, String> {
    match call("IsQuiet", &[])?.first() {
        Some(Value::Bool(on)) => Ok(*on),
        _ => Err("The notification service gave no answer.".into()),
    }
}

pub fn set(on: bool) -> Result<(), String> {
    call("SetQuiet", &[Value::Bool(on)]).map(drop)
}

//! udisks over D-Bus: its objects as plain maps, and calls to them. udisks asks for the password of
//! an administrator by itself, through polkit, when a change needs one.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Duration;

use g1::dbus::{Connection, Error, Value};
use g1::uic::tr;

pub const UDISKS: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
/// Some changes take hours, such as moving the contents of a full drive to shrink it.
const PATIENCE: Duration = Duration::from_secs(48 * 3600);

/// The properties of an interface.
pub type Props = BTreeMap<String, Value>;
/// The interfaces of an object, named by the last part of their name.
pub type Object = BTreeMap<String, Props>;
/// Every object of udisks by its path.
pub type Objects = BTreeMap<String, Object>;

fn entries(value: &Value) -> Vec<(&Value, &Value)> {
    let Value::Array(_, items) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::Entry(pair) => Some((&pair.0, &pair.1)),
            _ => None,
        })
        .collect()
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) | Value::Path(s) => s.clone(),
        _ => String::new(),
    }
}

/// The properties in an `a{sv}`.
pub fn props(value: &Value) -> Props {
    entries(value)
        .into_iter()
        .map(|(key, value)| {
            let value = match value {
                Value::Variant(inner) => (**inner).clone(),
                value => value.clone(),
            };
            (text(key), value)
        })
        .collect()
}

/// The reply of `GetManagedObjects`.
pub fn objects(reply: &[Value]) -> Objects {
    let mut all = Objects::new();
    for (path, interfaces) in reply.first().map(entries).unwrap_or_default() {
        let object = entries(interfaces)
            .into_iter()
            .map(|(interface, values)| {
                let name = text(interface);
                let name = name.rsplit('.').next().unwrap_or_default().to_owned();
                (name, props(values))
            })
            .collect();
        all.insert(text(path), object);
    }
    all
}

/// A property that is a text or the path of an object; empty without one.
pub fn string(props: &Props, key: &str) -> String {
    props.get(key).map(text).unwrap_or_default()
}

pub fn flag(props: &Props, key: &str) -> bool {
    matches!(props.get(key), Some(Value::Bool(true)))
}

/// A property that is a number of any kind, or 0.
pub fn number(props: &Props, key: &str) -> u64 {
    match props.get(key) {
        Some(Value::U64(n)) => *n,
        Some(Value::I64(n)) => (*n).max(0) as u64,
        Some(Value::U32(n)) => u64::from(*n),
        Some(Value::I32(n)) => (*n).max(0) as u64,
        Some(Value::U16(n)) => u64::from(*n),
        Some(Value::Byte(n)) => u64::from(*n),
        Some(Value::F64(n)) => *n as u64,
        _ => 0,
    }
}

/// The bytes of an `ay` without the NUL that ends a path.
pub fn bytes(value: &Value) -> Option<Vec<u8>> {
    let mut bytes: Vec<u8> = match value {
        Value::Bytes(bytes) => bytes.clone(),
        Value::Array(_, bytes) => bytes
            .iter()
            .filter_map(|b| match b {
                Value::Byte(b) => Some(*b),
                _ => None,
            })
            .collect(),
        _ => return None,
    };
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    Some(bytes)
}

/// The paths in an `aay`.
pub fn paths(value: Option<&Value>) -> Vec<PathBuf> {
    let Some(Value::Array(_, items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(bytes)
        .map(|bytes| PathBuf::from(OsString::from_vec(bytes)))
        .collect()
}

/// An `a{sv}`, which every method of udisks takes.
pub fn options(items: Vec<(&str, Value)>) -> Value {
    let items = items
        .into_iter()
        .map(|(key, value)| {
            let pair = (Value::String(key.into()), Value::Variant(Box::new(value)));
            Value::Entry(Box::new(pair))
        })
        .collect();
    Value::Array("{sv}".into(), items)
}

/// Everything udisks knows now.
pub fn read(bus: &mut Connection) -> Result<Objects, Error> {
    let reply = bus.call(
        UDISKS,
        ROOT,
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        &[],
    )?;
    Ok(objects(&reply))
}

/// Calls a method of `interface`, named without its prefix, and waits for as long as it takes.
pub fn call(
    object: &str,
    interface: &str,
    member: &str,
    body: &[Value],
) -> Result<Vec<Value>, String> {
    let mut bus = Connection::system().map_err(|e| e.to_string())?;
    bus.call_timeout = PATIENCE;
    let interface = format!("{UDISKS}.{interface}");
    bus.call(UDISKS, object, &interface, member, body)
        .map_err(|e| match e {
            Error::Remote { name, message } => explain(&name, &message),
            e => e.to_string(),
        })
}

fn explain(name: &str, message: &str) -> String {
    match name.rsplit('.').next().unwrap_or_default() {
        "DeviceBusy" => tr!("It is in use. Close the programs using it and try again."),
        "NotAuthorized" | "NotAuthorizedCanObtain" | "NotAuthorizedDismissed" => {
            tr!("Only an administrator can do this with an internal drive.")
        }
        _ if message.contains("target is busy") => {
            tr!("It is in use. Close the programs using it and try again.")
        }
        _ if message.contains("No key available") || message.contains("Failed to activate") => {
            tr!("That passphrase is wrong.")
        }
        _ => message.trim_start_matches("Error ").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_read_back() {
        let made = options(vec![
            ("label", Value::String("Photos".into())),
            ("size", Value::I32(-1)),
            ("dir", Value::Bytes(b"/mnt\0".to_vec())),
        ]);
        let props = props(&made);
        assert_eq!(string(&props, "label"), "Photos");
        assert_eq!((number(&props, "size"), number(&props, "none")), (0, 0));
        assert_eq!(bytes(&props["dir"]).as_deref(), Some(&b"/mnt"[..]));
    }

    #[test]
    fn errors_say_what_to_do() {
        let busy = explain("org.freedesktop.UDisks2.Error.DeviceBusy", "x");
        assert!(busy.starts_with("It is in use"));
        let wrong = explain("a.Failed", "Error unlocking: Failed to activate device");
        assert_eq!(wrong, "That passphrase is wrong.");
        assert_eq!(explain("a.Failed", "Error x"), "x");
    }
}

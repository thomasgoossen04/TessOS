//! Reading a D-Bus service's objects and properties, for `wifi` (iwd) and `bluetooth` (BlueZ).

use g1::dbus::{Connection, Error, Value};

/// An interface's properties, without their variants.
pub(crate) type Props = Vec<(String, Value)>;

/// An object a service manages, with the properties of each of its interfaces.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Object {
    pub(crate) path: String,
    pub(crate) interfaces: Vec<(String, Props)>,
}

impl Object {
    pub(crate) fn get(&self, interface: &str) -> Option<&Props> {
        self.interfaces
            .iter()
            .find_map(|(name, props)| (name == interface).then_some(props))
    }
}

pub(crate) fn prop<'a>(props: &'a Props, key: &str) -> Option<&'a Value> {
    props
        .iter()
        .find_map(|(name, value)| (name == key).then_some(value))
}

pub(crate) fn string(props: &Props, key: &str) -> Option<String> {
    match prop(props, key)? {
        Value::String(s) | Value::Path(s) => Some(s.clone()),
        _ => None,
    }
}

pub(crate) fn flag(props: &Props, key: &str) -> bool {
    matches!(prop(props, key), Some(Value::Bool(true)))
}

fn entries(value: &Value) -> impl Iterator<Item = &(Value, Value)> {
    let items = match value {
        Value::Array(_, items) => items.as_slice(),
        _ => &[],
    };
    items.iter().filter_map(|item| match item {
        Value::Entry(entry) => Some(entry.as_ref()),
        _ => None,
    })
}

fn key(value: &Value) -> Option<String> {
    match value {
        Value::String(s) | Value::Path(s) => Some(s.clone()),
        _ => None,
    }
}

fn unwrap(value: &Value) -> Value {
    match value {
        Value::Variant(inner) => unwrap(inner),
        other => other.clone(),
    }
}

/// An `a{sv}` as properties.
pub(crate) fn props(value: &Value) -> Props {
    entries(value)
        .filter_map(|(k, v)| Some((key(k)?, unwrap(v))))
        .collect()
}

/// The answer of `GetManagedObjects`, an `a{oa{sa{sv}}}`.
pub(crate) fn objects(body: &[Value]) -> Vec<Object> {
    let Some(all) = body.first() else {
        return Vec::new();
    };
    entries(all)
        .filter_map(|(path, interfaces)| {
            Some(Object {
                path: key(path)?,
                interfaces: entries(interfaces)
                    .filter_map(|(name, values)| Some((key(name)?, props(values))))
                    .collect(),
            })
        })
        .collect()
}

pub(crate) fn system() -> Result<Connection, String> {
    Connection::system().map_err(|e| format!("Can't reach the system bus: {e}"))
}

pub(crate) fn managed_objects(bus: &mut Connection, service: &str) -> Result<Vec<Object>, Error> {
    let body = bus.call(
        service,
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        &[],
    )?;
    Ok(objects(&body))
}

pub(crate) fn set(
    bus: &mut Connection,
    service: &str,
    path: &str,
    interface: &str,
    name: &str,
    value: Value,
) -> Result<(), Error> {
    bus.call(
        service,
        path,
        "org.freedesktop.DBus.Properties",
        "Set",
        &[
            Value::String(interface.into()),
            Value::String(name.into()),
            Value::Variant(Box::new(value)),
        ],
    )
    .map(drop)
}

/// A service's error in a sentence: its message, or the last part of its name.
pub(crate) fn said(error: &Error) -> String {
    match error {
        Error::Remote { name, message } if message.is_empty() => {
            name.rsplit('.').next().unwrap_or(name).to_owned()
        }
        Error::Remote { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// Whether the service isn't running.
pub(crate) fn absent(error: &Error) -> bool {
    matches!(error, Error::Remote { name, .. }
        if name == "org.freedesktop.DBus.Error.ServiceUnknown"
            || name == "org.freedesktop.DBus.Error.NameHasNoOwner")
}

/// An interface's name and properties, for samples.
#[cfg(test)]
pub(crate) type Interface<'a> = (&'a str, &'a [(&'a str, Value)]);

/// `GetManagedObjects`'s answer for `objects`.
#[cfg(test)]
pub(crate) fn sample(objects: &[(&str, &[Interface])]) -> Vec<Value> {
    let entry = |k: Value, v: Value| Value::Entry(Box::new((k, v)));
    let dict = |props: &[(&str, Value)]| {
        Value::Array(
            "{sv}".into(),
            props
                .iter()
                .map(|(k, v)| {
                    entry(
                        Value::String((*k).into()),
                        Value::Variant(Box::new(v.clone())),
                    )
                })
                .collect(),
        )
    };
    vec![Value::Array(
        "{oa{sa{sv}}}".into(),
        objects
            .iter()
            .map(|(path, interfaces)| {
                entry(
                    Value::Path((*path).into()),
                    Value::Array(
                        "{sa{sv}}".into(),
                        interfaces
                            .iter()
                            .map(|(name, props)| entry(Value::String((*name).into()), dict(props)))
                            .collect(),
                    ),
                )
            })
            .collect(),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_managed_objects_without_their_variants() {
        let body = sample(&[(
            "/a",
            &[(
                "x.Device",
                &[
                    ("Name", Value::String("wlan0".into())),
                    ("Powered", Value::Bool(true)),
                ],
            )],
        )]);
        let objects = objects(&body);
        let device = objects[0].get("x.Device").expect("interface");
        assert_eq!(objects[0].path, "/a");
        assert_eq!(string(device, "Name").as_deref(), Some("wlan0"));
        assert!(flag(device, "Powered") && !flag(device, "Missing"));
        assert!(objects[0].get("x.Other").is_none());
    }
}

//! Drives, through udisks: which there are, mounting, unlocking and ejecting them. udisks lets the
//! person at the computer mount removable drives without a password.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use g1::dbus::{Connection, Error, Value};

const UDISKS: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

type Props = BTreeMap<String, Value>;
/// Every object of udisks with the properties of its interfaces, named without their prefix.
type Objects = BTreeMap<String, BTreeMap<String, Props>>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Drive {
    /// Its name on the bus.
    pub(crate) object: String,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) mount: Option<PathBuf>,
    /// An encrypted drive that needs its passphrase.
    pub(crate) locked: bool,
    /// Whether it can be unplugged, which the eject button is for.
    pub(crate) removable: bool,
    /// The hardware it is on.
    drive: String,
    /// The encrypted drive it was unlocked from.
    crypt: Option<String>,
}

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

fn objects(reply: &[Value]) -> Objects {
    let mut all = Objects::new();
    for (path, interfaces) in reply.first().map(entries).unwrap_or_default() {
        let mut object = BTreeMap::new();
        for (interface, props) in entries(interfaces) {
            let props = entries(props)
                .into_iter()
                .map(|(key, value)| {
                    let value = match value {
                        Value::Variant(inner) => (**inner).clone(),
                        value => value.clone(),
                    };
                    (text(key), value)
                })
                .collect();
            let name = text(interface);
            let name = name.rsplit('.').next().unwrap_or_default().to_owned();
            object.insert(name, props);
        }
        all.insert(text(path), object);
    }
    all
}

/// The paths of an `aay`, which end in a NUL.
fn mount_points(value: Option<&Value>) -> Vec<PathBuf> {
    let Some(Value::Array(_, items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::Bytes(bytes) => Some(bytes.clone()),
            Value::Array(_, bytes) => Some(
                bytes
                    .iter()
                    .filter_map(|b| match b {
                        Value::Byte(b) => Some(*b),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        })
        .map(|mut bytes: Vec<u8>| {
            while bytes.last() == Some(&0) {
                bytes.pop();
            }
            PathBuf::from(OsString::from_vec(bytes))
        })
        .collect()
}

/// The drives to show: every file system but those of the system itself.
fn drives(all: &Objects) -> Vec<Drive> {
    let mut found = Vec::new();
    for (path, object) in all {
        let Some(block) = object.get("Block") else {
            continue;
        };
        let string = |props: &Props, key: &str| props.get(key).map(text).unwrap_or_default();
        let flag = |props: Option<&Props>, key: &str| {
            matches!(props.and_then(|p| p.get(key)), Some(Value::Bool(true)))
        };
        let locked = object.contains_key("Encrypted");
        let opened = all
            .values()
            .filter_map(|o| o.get("Block"))
            .any(|b| string(b, "CryptoBackingDevice") == *path);
        if flag(Some(block), "HintIgnore")
            || !(object.contains_key("Filesystem") || locked && !opened)
        {
            continue;
        }
        let crypt = Some(string(block, "CryptoBackingDevice")).filter(|c| c.len() > 1);
        // An unlocked drive names no hardware of its own.
        let holder = crypt
            .as_ref()
            .and_then(|c| all.get(c))
            .and_then(|o| o.get("Block"))
            .unwrap_or(block);
        let drive = string(holder, "Drive");
        let hardware = all.get(&drive).and_then(|o| o.get("Drive"));
        let system = flag(Some(holder), "HintSystem");
        let removable = !system || flag(hardware, "Removable") || flag(hardware, "Ejectable");
        let mounts = mount_points(object.get("Filesystem").and_then(|f| f.get("MountPoints")));
        let of_system = |m: &PathBuf| {
            m == Path::new("/")
                || ["/boot", "/efi", "/home", "/var", "/usr", "/nix"]
                    .iter()
                    .any(|s| m.starts_with(s))
        };
        if mounts.iter().any(of_system) {
            continue;
        }
        let size = match block.get("Size") {
            Some(Value::U64(size)) => *size,
            _ => 0,
        };
        let label = string(block, "IdLabel");
        let model = hardware.map(|h| string(h, "Model")).unwrap_or_default();
        let size_name = format!("{} drive", crate::entry::size_text(size));
        found.push(Drive {
            object: path.clone(),
            name: [
                label,
                if removable { model } else { String::new() },
                size_name,
            ]
            .into_iter()
            .find(|n| !n.trim().is_empty())
            .unwrap_or_default(),
            size,
            mount: mounts.into_iter().next(),
            locked,
            removable,
            drive,
            crypt,
        });
    }
    found.sort_by_key(|d| (!d.removable, d.name.to_lowercase(), d.object.clone()));
    found
}

fn read(bus: &mut Connection) -> Result<Vec<Drive>, Error> {
    let reply = bus.call(
        UDISKS,
        ROOT,
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        &[],
    )?;
    Ok(drives(&objects(&reply)))
}

/// Calls `changed` with the drives now and whenever they change, until it returns false.
pub(crate) fn watch(mut changed: impl FnMut(Vec<Drive>) -> bool) -> Result<(), Error> {
    let mut bus = Connection::system()?;
    bus.add_match(&format!("type='signal',sender='{UDISKS}'"))?;
    let mut last = read(&mut bus)?;
    if !changed(last.clone()) {
        return Ok(());
    }
    loop {
        bus.receive()?;
        // Plugging one in sends many signals; one look after them is enough.
        while bus.receive_timeout(Duration::from_millis(200)).is_ok() {}
        let now = read(&mut bus)?;
        if now != last {
            last = now;
            if !changed(last.clone()) {
                return Ok(());
            }
        }
    }
}

fn no_options() -> Value {
    Value::Array("{sv}".into(), Vec::new())
}

/// Calls udisks, which waits while a drive finishes writing.
fn call(object: &str, interface: &str, member: &str, body: &[Value]) -> Result<Vec<Value>, String> {
    let mut bus = Connection::system().map_err(|e| e.to_string())?;
    bus.call_timeout = Duration::from_secs(600);
    bus.call(
        UDISKS,
        object,
        &format!("{UDISKS}.{interface}"),
        member,
        body,
    )
    .map_err(|e| match e {
        Error::Remote { name, message } => explain(&name, &message),
        e => e.to_string(),
    })
}

fn explain(name: &str, message: &str) -> String {
    match name.rsplit('.').next().unwrap_or_default() {
        "DeviceBusy" => "It is in use. Close the programs using it and try again.".into(),
        "NotAuthorized" | "NotAuthorizedCanObtain" | "NotAuthorizedDismissed" => {
            "Only an administrator can do this with an internal drive.".into()
        }
        _ if message.contains("target is busy") => {
            "It is in use. Close the programs using it and try again.".into()
        }
        _ if message.contains("No key available") || message.contains("Failed to activate") => {
            "That passphrase is wrong.".into()
        }
        _ => message.trim_start_matches("Error ").to_owned(),
    }
}

pub(crate) fn mount(drive: &Drive) -> Result<PathBuf, String> {
    if let Some(mount) = &drive.mount {
        return Ok(mount.clone());
    }
    mount_object(&drive.object)
}

fn mount_object(object: &str) -> Result<PathBuf, String> {
    let reply = call(object, "Filesystem", "Mount", &[no_options()])?;
    match reply.as_slice() {
        [Value::String(path)] => Ok(path.into()),
        _ => Err("udisks gave no folder.".into()),
    }
}

/// Unlocks an encrypted drive and mounts what is in it.
pub(crate) fn unlock(drive: &Drive, passphrase: &str) -> Result<PathBuf, String> {
    let body = [Value::String(passphrase.into()), no_options()];
    match call(&drive.object, "Encrypted", "Unlock", &body)?.as_slice() {
        [Value::Path(inside)] => {
            // udisks finds the file system in it a moment later.
            let mut result = mount_object(inside);
            for _ in 0..20 {
                if result.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
                result = mount_object(inside);
            }
            result
        }
        _ => Err("udisks gave no drive.".into()),
    }
}

/// Unmounts every part of the drive's hardware, locks it and turns it off, so that it can be
/// pulled out. An internal drive is only unmounted.
pub(crate) fn eject(drive: &Drive, all: &[Drive]) -> Result<(), String> {
    let parts: Vec<&Drive> = all
        .iter()
        .filter(|d| {
            d.object == drive.object
                || drive.removable && drive.drive.len() > 1 && d.drive == drive.drive
        })
        .collect();
    for part in parts {
        if part.mount.is_some() {
            call(&part.object, "Filesystem", "Unmount", &[no_options()])?;
        }
        if let Some(crypt) = &part.crypt {
            call(crypt, "Encrypted", "Lock", &[no_options()])?;
        }
    }
    if !drive.removable || drive.drive.len() <= 1 {
        return Ok(());
    }
    let can = |key: &str| {
        let mut bus = Connection::system().ok()?;
        let body = [
            Value::String(format!("{UDISKS}.Drive")),
            Value::String(key.into()),
        ];
        let reply = bus
            .call(UDISKS, &drive.drive, PROPERTIES, "Get", &body)
            .ok()?;
        match reply.into_iter().next()? {
            Value::Variant(v) => matches!(*v, Value::Bool(true)).then_some(()),
            _ => None,
        }
    };
    // It is safe to pull out by now, so a drive that refuses these is no failure.
    if can("Ejectable").is_some() {
        let _ = call(&drive.drive, "Drive", "Eject", &[no_options()]);
    }
    if can("CanPowerOff").is_some() {
        let _ = call(&drive.drive, "Drive", "PowerOff", &[no_options()]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(signature: &str, items: Vec<(Value, Value)>) -> Value {
        let items = items
            .into_iter()
            .map(|i| Value::Entry(Box::new(i)))
            .collect();
        Value::Array(signature.into(), items)
    }

    fn string(s: &str) -> Value {
        Value::String(s.into())
    }

    fn block(
        device: &str,
        extra: Vec<(&str, Value)>,
        more: Option<(&str, Value)>,
    ) -> (Value, Value) {
        let prop = |(k, v): (&str, Value)| (string(k), Value::Variant(Box::new(v)));
        let mut interfaces = vec![(
            string("org.freedesktop.UDisks2.Block"),
            dict("{sv}", extra.into_iter().map(prop).collect()),
        )];
        if let Some((name, mounts)) = more {
            interfaces.push((
                string(&format!("org.freedesktop.UDisks2.{name}")),
                dict("{sv}", vec![prop(("MountPoints", mounts))]),
            ));
        }
        (Value::Path(device.into()), dict("{sa{sv}}", interfaces))
    }

    #[test]
    fn shows_what_the_owner_plugged_in() {
        let at = |path: &str| {
            let bytes = [path.as_bytes(), b"\0"].concat();
            Value::Array("ay".into(), vec![Value::Bytes(bytes)])
        };
        let none = || Value::Array("ay".into(), Vec::new());
        let path = |p: &str| Value::Path(p.into());
        let reply = [dict(
            "{oa{sa{sv}}}",
            vec![
                block(
                    "/sys",
                    vec![("HintSystem", Value::Bool(true))],
                    Some(("Filesystem", at("/"))),
                ),
                block(
                    "/stick",
                    vec![
                        ("IdLabel", string("HOLIDAY")),
                        ("Drive", path("/drives/usb")),
                    ],
                    Some(("Filesystem", at("/run/media/me/HOLIDAY"))),
                ),
                block(
                    "/crypt",
                    vec![("Size", Value::U64(64_000_000_000))],
                    Some(("Encrypted", none())),
                ),
                block("/opened", vec![], Some(("Encrypted", none()))),
                block(
                    "/inside",
                    vec![
                        ("CryptoBackingDevice", path("/opened")),
                        ("IdLabel", string("vault")),
                    ],
                    Some(("Filesystem", none())),
                ),
                block(
                    "/data",
                    vec![
                        ("HintSystem", Value::Bool(true)),
                        ("Size", Value::U64(2_000_000_000_000)),
                    ],
                    Some(("Filesystem", none())),
                ),
                block("/table", vec![], None),
            ],
        )];
        let all = drives(&objects(&reply));
        let seen: Vec<(&str, bool, bool)> = all
            .iter()
            .map(|d| (d.name.as_str(), d.locked, d.removable))
            .collect();
        assert_eq!(
            seen,
            [
                ("64.0 GB drive", true, true),
                ("HOLIDAY", false, true),
                ("vault", false, true),
                ("2.0 TB drive", false, false)
            ]
        );
        assert_eq!(
            all[1].mount.as_deref(),
            Some(Path::new("/run/media/me/HOLIDAY"))
        );
        assert_eq!(all[2].crypt.as_deref(), Some("/opened"));
    }
}

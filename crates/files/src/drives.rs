//! Drives, through udisks: which there are, mounting, unlocking and ejecting them. udisks lets the
//! person at the computer mount removable drives without a password.

use g1::uic::tr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use g1::dbus::{Connection, Error, Value};
use tess_disks::udisks::{self, Objects, Props, UDISKS, call, flag, number, paths, string};

const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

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

/// The drives to show: every file system but those of the system itself.
fn drives(all: &Objects) -> Vec<Drive> {
    let mut found = Vec::new();
    for (path, object) in all {
        let Some(block) = object.get("Block") else {
            continue;
        };
        let locked = object.contains_key("Encrypted");
        let opened = all
            .values()
            .filter_map(|o| o.get("Block"))
            .any(|b| string(b, "CryptoBackingDevice") == *path);
        if flag(block, "HintIgnore") || !(object.contains_key("Filesystem") || locked && !opened) {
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
        let can = |key: &str| hardware.is_some_and(|h: &Props| flag(h, key));
        let system = flag(holder, "HintSystem");
        let removable = !system || can("Removable") || can("Ejectable");
        let mounts = paths(object.get("Filesystem").and_then(|f| f.get("MountPoints")));
        let of_system = |m: &PathBuf| {
            m == Path::new("/")
                || ["/boot", "/efi", "/home", "/var", "/usr", "/nix"]
                    .iter()
                    .any(|s| m.starts_with(s))
        };
        if mounts.iter().any(of_system) {
            continue;
        }
        let size = number(block, "Size");
        let label = string(block, "IdLabel");
        let model = hardware.map(|h| string(h, "Model")).unwrap_or_default();
        let size_name = tr!("{size} drive", size = crate::entry::size_text(size));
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
    Ok(drives(&udisks::read(bus)?))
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
    udisks::options(Vec::new())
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
        _ => Err(tr!("udisks gave no folder.")),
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
        _ => Err(tr!("udisks gave no drive.")),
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
    use tess_disks::udisks::objects;

    fn dict(signature: &str, items: Vec<(Value, Value)>) -> Value {
        let items = items
            .into_iter()
            .map(|i| Value::Entry(Box::new(i)))
            .collect();
        Value::Array(signature.into(), items)
    }

    fn text(s: &str) -> Value {
        Value::String(s.into())
    }

    fn block(
        device: &str,
        extra: Vec<(&str, Value)>,
        more: Option<(&str, Value)>,
    ) -> (Value, Value) {
        let prop = |(k, v): (&str, Value)| (text(k), Value::Variant(Box::new(v)));
        let mut interfaces = vec![(
            text("org.freedesktop.UDisks2.Block"),
            dict("{sv}", extra.into_iter().map(prop).collect()),
        )];
        if let Some((name, mounts)) = more {
            interfaces.push((
                text(&format!("org.freedesktop.UDisks2.{name}")),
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
                    vec![("IdLabel", text("HOLIDAY")), ("Drive", path("/drives/usb"))],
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
                        ("IdLabel", text("vault")),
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

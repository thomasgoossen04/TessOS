//! Bluetooth through BlueZ's D-Bus API: the adapter, its devices, searching, pairing, connecting
//! and removing. Pairing registers no agent, so BlueZ pairs the way a device without a screen or
//! keys does, which headphones, mice and most keyboards accept. Each call blocks, so apps run them
//! off their UI thread.

use crate::props::{self, Object, flag, string};
use g1::dbus::Value;
use std::time::Duration;

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// The D-Bus object, which the calls below take.
    pub path: String,
    pub name: String,
    pub address: String,
    /// BlueZ's kind of device, such as `audio-headphones` or `input-mouse`; may be empty.
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bluetooth {
    /// The adapter's object.
    pub path: String,
    pub name: String,
    pub powered: bool,
    pub discovering: bool,
    /// Paired first, then by name. A device found nearby is listed only once it has a name.
    pub devices: Vec<Device>,
}

impl Bluetooth {
    pub fn sample() -> Bluetooth {
        let device = |name: &str, icon: &str, paired, connected| Device {
            path: format!("/sample/{name}"),
            name: name.into(),
            address: "00:1A:7D:DA:71:13".into(),
            icon: icon.into(),
            paired,
            connected,
        };
        Bluetooth {
            path: "/sample".into(),
            name: "tessos".into(),
            powered: true,
            discovering: false,
            devices: vec![
                device("Headphones", "audio-headphones", true, true),
                device("Mouse", "input-mouse", true, false),
                device("Speaker", "audio-card", false, false),
            ],
        }
    }
}

fn parse(objects: &[Object]) -> Option<Bluetooth> {
    let (path, adapter) = objects
        .iter()
        .find_map(|o| Some((o.path.clone(), o.get(ADAPTER)?)))?;
    let prefix = format!("{path}/");
    let mut devices: Vec<Device> = objects
        .iter()
        .filter(|o| o.path.starts_with(&prefix))
        .filter_map(|o| {
            let props = o.get(DEVICE)?;
            let paired = flag(props, "Paired");
            let name =
                string(props, "Name").or_else(|| paired.then(|| string(props, "Alias"))?)?;
            Some(Device {
                path: o.path.clone(),
                name,
                address: string(props, "Address").unwrap_or_default(),
                icon: string(props, "Icon").unwrap_or_default(),
                paired,
                connected: flag(props, "Connected"),
            })
        })
        .collect();
    devices.sort_by(|a, b| {
        b.paired
            .cmp(&a.paired)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Some(Bluetooth {
        path,
        name: string(adapter, "Alias")
            .or_else(|| string(adapter, "Name"))
            .unwrap_or_default(),
        powered: flag(adapter, "Powered"),
        discovering: flag(adapter, "Discovering"),
        devices,
    })
}

/// The first adapter and its devices; `None` without an adapter.
pub fn read() -> Result<Option<Bluetooth>, String> {
    let mut bus = props::system()?;
    match props::managed_objects(&mut bus, BLUEZ) {
        Ok(objects) => Ok(parse(&objects)),
        Err(e) if props::absent(&e) => Err("The Bluetooth service isn't running.".into()),
        Err(e) => Err(props::said(&e)),
    }
}

fn call(path: &str, interface: &str, member: &str, body: &[Value]) -> Result<(), String> {
    let mut bus = props::system()?;
    // Pairing and connecting wait for the device.
    bus.call_timeout = Duration::from_secs(60);
    bus.call(BLUEZ, path, interface, member, body)
        .map(drop)
        .map_err(|e| props::said(&e))
}

pub fn set_powered(adapter: &str, on: bool) -> Result<(), String> {
    let mut bus = props::system()?;
    props::set(
        &mut bus,
        BLUEZ,
        adapter,
        ADAPTER,
        "Powered",
        Value::Bool(on),
    )
    .map_err(|e| props::said(&e))
}

/// Looks for devices nearby for `time`. BlueZ stops a search when the connection that started it
/// closes, so this holds its connection for that long.
pub fn search(adapter: &str, time: Duration) -> Result<(), String> {
    let mut bus = props::system()?;
    bus.call(BLUEZ, adapter, ADAPTER, "StartDiscovery", &[])
        .map_err(|e| props::said(&e))?;
    std::thread::sleep(time);
    drop(bus.call(BLUEZ, adapter, ADAPTER, "StopDiscovery", &[]));
    Ok(())
}

/// Pairs `device`, trusts it so it may connect again by itself, and connects it.
pub fn pair(device: &str) -> Result<(), String> {
    call(device, DEVICE, "Pair", &[])?;
    let mut bus = props::system()?;
    props::set(
        &mut bus,
        BLUEZ,
        device,
        DEVICE,
        "Trusted",
        Value::Bool(true),
    )
    .map_err(|e| props::said(&e))?;
    connect(device)
}

pub fn connect(device: &str) -> Result<(), String> {
    call(device, DEVICE, "Connect", &[])
}

pub fn disconnect(device: &str) -> Result<(), String> {
    call(device, DEVICE, "Disconnect", &[])
}

/// Unpairs and forgets `device`.
pub fn remove(adapter: &str, device: &str) -> Result<(), String> {
    call(
        adapter,
        ADAPTER,
        "RemoveDevice",
        &[Value::Path(device.into())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::sample;

    #[test]
    fn lists_paired_devices_first_and_named_ones_found_nearby() {
        let body = sample(&[
            (
                "/org/bluez/hci0",
                &[(
                    ADAPTER,
                    &[
                        ("Alias", Value::String("tessos".into())),
                        ("Powered", Value::Bool(true)),
                        ("Discovering", Value::Bool(true)),
                    ],
                )],
            ),
            (
                "/org/bluez/hci0/dev_A",
                &[(
                    DEVICE,
                    &[
                        ("Name", Value::String("Speaker".into())),
                        ("Address", Value::String("A".into())),
                    ],
                )],
            ),
            (
                "/org/bluez/hci0/dev_B",
                &[(
                    DEVICE,
                    &[
                        ("Alias", Value::String("B-B".into())),
                        ("Paired", Value::Bool(true)),
                        ("Connected", Value::Bool(true)),
                    ],
                )],
            ),
            (
                "/org/bluez/hci0/dev_C",
                &[(DEVICE, &[("Alias", Value::String("C-C".into()))])],
            ),
        ]);
        let bt = parse(&props::objects(&body)).expect("an adapter");
        assert_eq!(bt.name, "tessos");
        assert!(bt.powered && bt.discovering);
        let names: Vec<&str> = bt.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["B-B", "Speaker"]);
        assert!(bt.devices[0].paired && bt.devices[0].connected);
        assert!(parse(&[]).is_none());
    }
}

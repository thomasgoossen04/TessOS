//! Bluetooth through BlueZ's D-Bus API: the adapters, the devices of the one in use, searching,
//! pairing, connecting and removing. Pairing registers no agent, so BlueZ pairs the way a device without a screen or
//! keys does, which headphones, mice and most keyboards accept. Each call blocks, so apps run them
//! off their UI thread.
//!
//! Using one adapter only blocks the others with rfkill, which switches their radio off. systemd
//! keeps that for each USB port or slot and restores it at start, so no setting is saved here.

use crate::props::{self, Object, Props, flag, prop, string};
use g1::dbus::{Error, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
/// Pairing and connecting wait for the device.
const WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// The D-Bus object, which the calls below take.
    pub path: String,
    pub name: String,
    pub address: String,
    /// BlueZ's kind of device, such as `audio-headphones` or `input-mouse`; may be empty.
    pub icon: String,
    /// It offers a microphone, for calls.
    pub microphone: bool,
    pub paired: bool,
    pub connected: bool,
}

/// A Bluetooth radio of this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Adapter {
    pub path: String,
    /// What it is known by: its number changes when it is plugged in again.
    pub address: String,
    /// What the maker calls it.
    pub product: String,
    /// It is on the Wi-Fi card, with which it shares the antennas.
    pub with_wifi: bool,
    pub powered: bool,
    /// Its radio is switched off, so that it can't be turned on.
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bluetooth {
    /// The object of the adapter in use, which the rest is about.
    pub path: String,
    pub name: String,
    pub powered: bool,
    pub discovering: bool,
    /// Paired first, then by name. A device found nearby is listed only once it has a name.
    pub devices: Vec<Device>,
    /// All of them, by address.
    pub adapters: Vec<Adapter>,
}

impl Bluetooth {
    /// The adapter that is the only one in use, if the others are blocked.
    pub fn only(&self) -> Option<&Adapter> {
        let mut free = self.adapters.iter().filter(|a| !a.blocked);
        let one = free.next()?;
        (free.next().is_none() && self.adapters.len() > 1).then_some(one)
    }

    /// Whether the adapter in use is blocked, as when the one chosen instead is not plugged in.
    pub fn blocked(&self) -> bool {
        self.adapters
            .iter()
            .any(|a| a.path == self.path && a.blocked)
    }

    pub fn sample() -> Bluetooth {
        let device = |name: &str, icon: &str, paired, connected| Device {
            path: format!("/sample/{name}"),
            name: name.into(),
            address: "00:1A:7D:DA:71:13".into(),
            icon: icon.into(),
            microphone: icon == "audio-headphones",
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
            adapters: vec![
                Adapter {
                    path: "/sample".into(),
                    address: "00:1A:7D:DA:71:01".into(),
                    product: "Bluetooth Radio".into(),
                    with_wifi: true,
                    powered: true,
                    blocked: false,
                },
                Adapter {
                    path: "/sample2".into(),
                    address: "8C:68:8B:00:00:02".into(),
                    product: "Bluetooth 5.4 Radio".into(),
                    powered: true,
                    ..Adapter::default()
                },
            ],
        }
    }
}

fn adapters(objects: &[Object]) -> Vec<Adapter> {
    let mut adapters: Vec<Adapter> = objects
        .iter()
        .filter_map(|o| {
            let props = o.get(ADAPTER)?;
            Some(Adapter {
                path: o.path.clone(),
                address: string(props, "Address").unwrap_or_default(),
                powered: flag(props, "Powered"),
                blocked: string(props, "PowerState").is_some_and(|s| s == "off-blocked"),
                ..Adapter::default()
            })
        })
        .collect();
    adapters.sort_by(|a, b| a.address.cmp(&b.address));
    adapters
}

/// Whether a device has one of the profiles for calls: Hands-Free, or Headset under either number.
fn has_microphone(props: &Props) -> bool {
    const CALLS: [&str; 3] = ["0000111e", "00001108", "00001131"];
    let Some(Value::Array(_, services)) = prop(props, "UUIDs") else {
        return false;
    };
    services.iter().any(|service| {
        matches!(service, Value::String(id)
            if CALLS.iter().any(|call| id.to_ascii_lowercase().starts_with(call)))
    })
}

fn parse(objects: &[Object]) -> Option<Bluetooth> {
    let adapters = adapters(objects);
    // BlueZ lists its objects in any order.
    let used = adapters.iter().min_by_key(|a| (a.blocked, !a.powered))?;
    let path = used.path.clone();
    let adapter = objects.iter().find(|o| o.path == path)?.get(ADAPTER)?;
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
                microphone: has_microphone(props),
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
        adapters,
    })
}

/// The folder of the adapter with the object `path` in sysfs.
fn folder(path: &str) -> PathBuf {
    let name = path.rsplit('/').next().unwrap_or(path);
    Path::new("/sys/class/bluetooth").join(name)
}

fn text(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// The addresses of the Wi-Fi cards.
fn wifi_addresses() -> Vec<String> {
    let cards = std::fs::read_dir("/sys/class/ieee80211")
        .into_iter()
        .flatten();
    cards
        .flatten()
        .filter_map(|card| text(&card.path().join("macaddress")))
        .collect()
}

/// Whether two addresses are of one card: makers number the radios on it in a row.
fn neighbours(a: &str, b: &str) -> bool {
    let number = |address: &str| u64::from_str_radix(&address.replace(':', ""), 16).ok();
    matches!((number(a), number(b)), (Some(a), Some(b)) if a.abs_diff(b) <= 4)
}

/// The adapter in use and its devices; `None` without an adapter.
pub fn read() -> Result<Option<Bluetooth>, String> {
    let mut bus = props::system()?;
    match props::managed_objects(&mut bus, BLUEZ) {
        Ok(objects) => {
            let mut bluetooth = parse(&objects);
            let wifi = wifi_addresses();
            for adapter in bluetooth.iter_mut().flat_map(|b| &mut b.adapters) {
                let device = folder(&adapter.path).join("device/../product");
                adapter.product = text(&device).unwrap_or_else(|| "Bluetooth adapter".into());
                adapter.with_wifi = wifi.iter().any(|w| neighbours(w, &adapter.address));
            }
            Ok(bluetooth)
        }
        Err(e) if props::absent(&e) => Err("The Bluetooth service isn't running.".into()),
        Err(e) => Err(props::said(&e)),
    }
}

fn call(path: &str, interface: &str, member: &str, body: &[Value]) -> Result<(), String> {
    let mut bus = props::system()?;
    bus.call_timeout = WAIT;
    bus.call(BLUEZ, path, interface, member, body)
        .map(drop)
        .map_err(|e| props::said(&e))
}

/// Turns `adapter` on or off. Turning it on takes away its block, if it has one.
pub fn set_powered(adapter: &str, on: bool) -> Result<(), String> {
    let unblocked = on && set_blocked(adapter, false).unwrap_or(false);
    let mut bus = props::system()?;
    let start = Instant::now();
    loop {
        let set = props::set(
            &mut bus,
            BLUEZ,
            adapter,
            ADAPTER,
            "Powered",
            Value::Bool(on),
        );
        match set {
            // BlueZ hears of the block being gone a moment later.
            Err(_) if unblocked && start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(200));
            }
            result => return result.map_err(|e| props::said(&e)),
        }
    }
}

/// What `/dev/rfkill` takes to block or free the radio with the number `index`: the kernel's
/// `struct rfkill_event` with the operation "change".
fn rfkill_event(index: u32, blocked: bool) -> [u8; 8] {
    const BLUETOOTH: u8 = 2;
    const CHANGE: u8 = 2;
    let [a, b, c, d] = index.to_ne_bytes();
    [a, b, c, d, BLUETOOTH, CHANGE, u8::from(blocked), 0]
}

/// Blocks or frees the radio of `adapter`, which whoever sits at the computer may do. Returns
/// whether that changed it.
fn set_blocked(adapter: &str, blocked: bool) -> Result<bool, String> {
    let entries = std::fs::read_dir(folder(adapter)).into_iter().flatten();
    let radio = entries
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with("rfkill"))
        .map(|entry| entry.path());
    let number = |name| text(&radio.as_ref()?.join(name))?.parse::<u32>().ok();
    let Some(index) = number("index") else {
        return Err("This Bluetooth adapter can't be switched off by itself.".into());
    };
    if number("soft") == Some(u32::from(blocked)) {
        return Ok(false);
    }
    std::fs::write("/dev/rfkill", rfkill_event(index, blocked))
        .map_err(|e| format!("can't switch the Bluetooth adapter: {e}"))?;
    Ok(true)
}

/// Uses only the adapter with `address` and switches the radio of the others off, or uses all of
/// them again.
pub fn use_only(address: Option<&str>) -> Result<(), String> {
    let mut bus = props::system()?;
    let objects = props::managed_objects(&mut bus, BLUEZ).map_err(|e| props::said(&e))?;
    let (used, others): (Vec<Adapter>, Vec<Adapter>) = adapters(&objects)
        .into_iter()
        .partition(|a| address.is_none_or(|address| a.address == address));
    if used.is_empty() {
        return Err("That Bluetooth adapter is not plugged in.".into());
    }
    // The chosen one first, so that a failure leaves the others on.
    for adapter in &used {
        set_powered(&adapter.path, true)?;
    }
    for adapter in &others {
        set_blocked(&adapter.path, true)?;
    }
    Ok(())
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
    let (adapter, _) = device.rsplit_once('/').ok_or("That is not a device.")?;
    let mut bus = props::system()?;
    let was = bus
        .call(
            BLUEZ,
            adapter,
            "org.freedesktop.DBus.Properties",
            "Get",
            &[
                Value::String(ADAPTER.into()),
                Value::String("Pairable".into()),
            ],
        )
        .map_err(|e| props::said(&e))?;
    let was = matches!(was.first(), Some(Value::Variant(v)) if **v == Value::Bool(true));
    if was {
        return pair_and_connect(device);
    }
    // Without an agent BlueZ leaves this off. The device then pairs too, but only until it
    // disconnects: the kernel asks for a pairing that neither side keeps.
    let mut set = |on| {
        let on = Value::Bool(on);
        props::set(&mut bus, BLUEZ, adapter, ADAPTER, "Pairable", on).map_err(|e| props::said(&e))
    };
    set(true)?;
    let result = pair_and_connect(device);
    drop(set(false));
    result
}

fn pair_and_connect(device: &str) -> Result<(), String> {
    let mut bus = props::system()?;
    bus.call_timeout = WAIT;
    bus.call(BLUEZ, device, DEVICE, "Pair", &[])
        .map_err(|e| pairing_failed(&e))?;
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

/// Why pairing failed, with what to do when the device didn't answer or refused.
fn pairing_failed(error: &Error) -> String {
    let said = props::said(error);
    match error {
        Error::Remote { name, .. }
            if name.starts_with("org.bluez.Error.Authentication")
                || name == "org.bluez.Error.ConnectionAttemptFailed" =>
        {
            format!("{said}. Put the device in pairing mode and try again.")
        }
        _ => said,
    }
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

    #[test]
    fn a_device_with_a_profile_for_calls_has_a_microphone() {
        let with = |service: &str| {
            let id = Value::String(format!("{service}-0000-1000-8000-00805f9b34fb"));
            has_microphone(&vec![("UUIDs".into(), Value::Array("s".into(), vec![id]))])
        };
        assert!(with("0000111e") && with("0000111E") && with("00001108"));
        assert!(!with("0000110b"), "only plays music");
        assert!(!has_microphone(&Vec::new()));
    }

    #[test]
    fn the_adapter_in_use_is_one_that_works() {
        let adapter = |address: &str, state: &str| {
            [
                ("Address", Value::String(address.into())),
                ("Powered", Value::Bool(state == "on")),
                ("PowerState", Value::String(state.into())),
            ]
        };
        let used = |first: &str, second: &str| {
            let (first, second) = (adapter("A", first), adapter("B", second));
            let body = sample(&[
                ("/org/bluez/hci1", &[(ADAPTER, &second)]),
                ("/org/bluez/hci0", &[(ADAPTER, &first)]),
            ]);
            let bt = parse(&props::objects(&body)).expect("an adapter");
            let only = bt.only().map(|a| a.address.clone());
            (bt.path.clone(), only, bt.blocked())
        };
        let (a, b) = ("/org/bluez/hci0".to_string(), "/org/bluez/hci1".to_string());
        assert_eq!(used("on", "on"), (a.clone(), None, false));
        assert_eq!(used("off", "on"), (b.clone(), None, false));
        assert_eq!(used("off-blocked", "off"), (b, Some("B".into()), false));
        assert_eq!(used("off-blocked", "off-blocked"), (a, None, true));
    }

    #[test]
    fn radios_of_one_card_have_addresses_in_a_row() {
        assert!(neighbours("f8:3d:c6:38:02:e2", "F8:3D:C6:38:02:E3"));
        assert!(!neighbours("f8:3d:c6:38:02:e2", "8C:68:8B:61:B4:88"));
        assert!(!neighbours("", ""));
    }

    #[test]
    fn a_device_that_refuses_to_pair_needs_pairing_mode() {
        let failed = |name: &str, message: &str| {
            pairing_failed(&Error::Remote {
                name: format!("org.bluez.Error.{name}"),
                message: message.into(),
            })
        };
        assert_eq!(
            failed("AuthenticationFailed", "Authentication Failed"),
            "Authentication Failed. Put the device in pairing mode and try again."
        );
        assert!(failed("ConnectionAttemptFailed", "Page Timeout").contains("pairing mode"));
        assert_eq!(failed("InProgress", "In Progress"), "In Progress");
    }

    #[test]
    fn a_radio_is_blocked_by_its_number() {
        let event = rfkill_event(3, true);
        assert_eq!(event[..4], 3u32.to_ne_bytes());
        assert_eq!(event[4..], [2, 2, 1, 0]);
    }
}

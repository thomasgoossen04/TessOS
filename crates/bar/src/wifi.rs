//! Wi-Fi through iwd's D-Bus API: the device, the networks in range and the known ones, scanning,
//! joining, leaving and forgetting. A passphrase goes to iwd through an agent this module
//! registers for the join, never through a command line. Each call blocks, so apps run them off
//! their UI thread.

use crate::props::{self, Object, Props, flag, string};
use g1::dbus::{Connection, Kind, Value};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

const IWD: &str = "net.connman.iwd";
const DEVICE: &str = "net.connman.iwd.Device";
const STATION: &str = "net.connman.iwd.Station";
const NETWORK: &str = "net.connman.iwd.Network";
const KNOWN: &str = "net.connman.iwd.KnownNetwork";
/// The object the passphrase agent answers at.
const AGENT: &str = "/org/tessos/wifi_agent";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// The D-Bus object, which `connect` takes.
    pub path: String,
    pub name: String,
    /// `open`, `psk`, `8021x` or `wep`.
    pub security: String,
    /// Out of 4.
    pub signal: u8,
    pub connected: bool,
    /// iwd has its passphrase, so joining asks for none.
    pub known: bool,
}

impl Network {
    pub fn secured(&self) -> bool {
        self.security != "open"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wifi {
    /// The device's object, which `scan`, `disconnect` and `set_powered` take.
    pub path: String,
    /// The interface, such as `wlan0`.
    pub device: String,
    pub powered: bool,
    /// iwd's station state: `connected`, `connecting`, `disconnected`, `disconnecting` or
    /// `roaming`; empty while the device is off.
    pub state: String,
    pub scanning: bool,
    /// Strongest first.
    pub networks: Vec<Network>,
    pub known: Vec<Known>,
}

impl Wifi {
    pub fn connected(&self) -> Option<&Network> {
        self.networks.iter().find(|n| n.connected)
    }

    pub fn sample() -> Wifi {
        let network = |name: &str, security: &str, signal, connected, known| Network {
            path: format!("/sample/{name}"),
            name: name.into(),
            security: security.into(),
            signal,
            connected,
            known,
        };
        Wifi {
            path: "/sample".into(),
            device: "wlan0".into(),
            powered: true,
            state: "connected".into(),
            scanning: false,
            networks: vec![
                network("TessNet", "psk", 4, true, true),
                network("Neighbours", "psk", 3, false, false),
                network("Café Guest", "open", 2, false, false),
            ],
            known: vec![
                Known {
                    path: "/sample/known/TessNet".into(),
                    name: "TessNet".into(),
                },
                Known {
                    path: "/sample/known/Office".into(),
                    name: "Office".into(),
                },
            ],
        }
    }
}

/// iwd gives a signal in hundredths of a dBm; iwctl draws four bars at about these steps.
fn bars(strength: i16) -> u8 {
    match strength {
        s if s >= -6000 => 4,
        s if s >= -6700 => 3,
        s if s >= -7500 => 2,
        _ => 1,
    }
}

/// The first Wi-Fi device, from iwd's objects and its station's networks with their strength.
fn parse(objects: &[Object], ordered: &[(String, i16)]) -> Option<Wifi> {
    let (path, device) = objects
        .iter()
        .find_map(|o| Some((o.path.clone(), o.get(DEVICE)?)))?;
    let station = objects
        .iter()
        .find(|o| o.path == path)
        .and_then(|o| o.get(STATION));
    let network =
        |p: &str| -> Option<&Props> { objects.iter().find(|o| o.path == p)?.get(NETWORK) };
    let networks = ordered
        .iter()
        .filter_map(|(p, strength)| {
            let props = network(p)?;
            Some(Network {
                path: p.clone(),
                name: string(props, "Name")?,
                security: string(props, "Type").unwrap_or_default(),
                signal: bars(*strength),
                connected: flag(props, "Connected"),
                known: props::prop(props, "KnownNetwork").is_some(),
            })
        })
        .collect();
    let mut known: Vec<Known> = objects
        .iter()
        .filter_map(|o| {
            Some(Known {
                path: o.path.clone(),
                name: string(o.get(KNOWN)?, "Name")?,
            })
        })
        .collect();
    known.sort_by_key(|k| k.name.to_lowercase());
    Some(Wifi {
        path,
        device: string(device, "Name").unwrap_or_default(),
        powered: flag(device, "Powered"),
        state: station.and_then(|s| string(s, "State")).unwrap_or_default(),
        scanning: station.is_some_and(|s| flag(s, "Scanning")),
        networks,
        known,
    })
}

fn ordered(body: &[Value]) -> Vec<(String, i16)> {
    let Some(Value::Array(_, items)) = body.first() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::Struct(fields) => match fields.as_slice() {
                [Value::Path(path), Value::I16(strength)] => Some((path.clone(), *strength)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The Wi-Fi device and its networks; `None` without a Wi-Fi device.
pub fn read() -> Result<Option<Wifi>, String> {
    let mut bus = props::system()?;
    let objects = match props::managed_objects(&mut bus, IWD) {
        Ok(objects) => objects,
        Err(e) if props::absent(&e) => return Err("The Wi-Fi service (iwd) isn't running.".into()),
        Err(e) => return Err(props::said(&e)),
    };
    let station = objects
        .iter()
        .find(|o| o.get(DEVICE).is_some() && o.get(STATION).is_some())
        .map(|o| o.path.clone());
    let ordered = match station {
        Some(path) => bus
            .call(IWD, &path, STATION, "GetOrderedNetworks", &[])
            .map(|body| ordered(&body))
            .unwrap_or_default(),
        None => Vec::new(),
    };
    Ok(parse(&objects, &ordered))
}

fn call(path: &str, interface: &str, member: &str) -> Result<(), String> {
    let mut bus = props::system()?;
    bus.call(IWD, path, interface, member, &[])
        .map(drop)
        .map_err(|e| props::said(&e))
}

/// Starts a scan; `read` shows what it finds a few seconds later.
pub fn scan(device: &str) -> Result<(), String> {
    match call(device, STATION, "Scan") {
        // A scan that already runs is fine.
        Err(e) if e.contains("Busy") || e.contains("busy") => Ok(()),
        done => done,
    }
}

pub fn disconnect(device: &str) -> Result<(), String> {
    call(device, STATION, "Disconnect")
}

pub fn forget(known: &str) -> Result<(), String> {
    call(known, KNOWN, "Forget")
}

pub fn set_powered(device: &str, on: bool) -> Result<(), String> {
    let mut bus = props::system()?;
    props::set(&mut bus, IWD, device, DEVICE, "Powered", Value::Bool(on))
        .map_err(|e| props::said(&e))
}

/// Joins `network`, answering iwd with `passphrase` if it asks for one. Waits until iwd has
/// connected or given up.
pub fn connect(network: &str, passphrase: Option<&str>) -> Result<(), String> {
    let agent = passphrase.map(Agent::start).transpose()?;
    let mut bus = props::system()?;
    bus.call_timeout = Duration::from_secs(60);
    let joined = bus.call(IWD, network, NETWORK, "Connect", &[]);
    drop(agent);
    joined.map(drop).map_err(|e| match &e {
        g1::dbus::Error::Remote { name, .. } if name.ends_with(".Failed") => {
            "Couldn't join. Check the passphrase.".to_owned()
        }
        g1::dbus::Error::Remote { name, .. } if name.ends_with(".Aborted") => {
            "Joining was cancelled.".to_owned()
        }
        _ => props::said(&e),
    })
}

/// Answers iwd's passphrase requests on a connection of its own while another one waits for the
/// join, since a connection waiting for a reply answers no calls. iwd asks the agent of the
/// program that joins, or else the first one registered.
struct Agent {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Agent {
    fn start(passphrase: &str) -> Result<Agent, String> {
        let mut bus = props::system()?;
        bus.call(
            IWD,
            "/net/connman/iwd",
            "net.connman.iwd.AgentManager",
            "RegisterAgent",
            &[Value::Path(AGENT.into())],
        )
        .map_err(|e| props::said(&e))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let passphrase = passphrase.to_owned();
        let thread = std::thread::spawn(move || serve(&mut bus, &passphrase, &stopped));
        Ok(Agent {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

fn serve(bus: &mut Connection, passphrase: &str, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let msg = match bus.receive_timeout(Duration::from_millis(200)) {
            Ok(msg) => msg,
            Err(g1::dbus::Error::Timeout) => continue,
            Err(_) => return,
        };
        if msg.kind != Kind::Call || msg.path != AGENT {
            continue;
        }
        drop(match msg.member.as_str() {
            "RequestPassphrase" => bus.reply(&msg, &[Value::String(passphrase.into())]),
            "Release" | "Cancel" => bus.reply(&msg, &[]),
            _ => bus.reply_error(&msg, "net.connman.iwd.Agent.Error.Canceled", "Not offered"),
        });
    }
    drop(bus.call(
        IWD,
        "/net/connman/iwd",
        "net.connman.iwd.AgentManager",
        "UnregisterAgent",
        &[Value::Path(AGENT.into())],
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::sample;

    #[test]
    fn reads_the_device_its_networks_and_the_known_ones() {
        let body = sample(&[
            (
                "/net/connman/iwd/0/3",
                &[
                    (
                        "net.connman.iwd.Device",
                        &[
                            ("Name", Value::String("wlan0".into())),
                            ("Powered", Value::Bool(true)),
                        ],
                    ),
                    (
                        "net.connman.iwd.Station",
                        &[
                            ("State", Value::String("connected".into())),
                            ("Scanning", Value::Bool(false)),
                        ],
                    ),
                ],
            ),
            (
                "/net/connman/iwd/0/3/a_psk",
                &[(
                    "net.connman.iwd.Network",
                    &[
                        ("Name", Value::String("Home".into())),
                        ("Type", Value::String("psk".into())),
                        ("Connected", Value::Bool(true)),
                        ("KnownNetwork", Value::Path("/net/connman/iwd/k1".into())),
                    ],
                )],
            ),
            (
                "/net/connman/iwd/0/3/b_open",
                &[(
                    "net.connman.iwd.Network",
                    &[
                        ("Name", Value::String("Café".into())),
                        ("Type", Value::String("open".into())),
                        ("Connected", Value::Bool(false)),
                    ],
                )],
            ),
            (
                "/net/connman/iwd/k1",
                &[(
                    "net.connman.iwd.KnownNetwork",
                    &[("Name", Value::String("Home".into()))],
                )],
            ),
        ]);
        let order = vec![Value::Array(
            "(on)".into(),
            vec![
                Value::Struct(vec![
                    Value::Path("/net/connman/iwd/0/3/a_psk".into()),
                    Value::I16(-5200),
                ]),
                Value::Struct(vec![
                    Value::Path("/net/connman/iwd/0/3/b_open".into()),
                    Value::I16(-7800),
                ]),
            ],
        )];
        let wifi = parse(&props::objects(&body), &ordered(&order)).expect("a device");
        assert_eq!(wifi.device, "wlan0");
        assert!(wifi.powered && wifi.state == "connected");
        assert_eq!(wifi.connected().map(|n| n.name.as_str()), Some("Home"));
        let home = &wifi.networks[0];
        assert!(home.known && home.secured() && home.signal == 4);
        let cafe = &wifi.networks[1];
        assert!(!cafe.known && !cafe.secured() && cafe.signal == 1);
        assert_eq!(
            wifi.known,
            vec![Known {
                path: "/net/connman/iwd/k1".into(),
                name: "Home".into(),
            }]
        );
        assert!(parse(&[], &[]).is_none());
    }
}

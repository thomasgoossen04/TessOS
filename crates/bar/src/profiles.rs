//! The power profile, through power-profiles-daemon. Whoever is logged in at the computer may
//! change it, and the daemon keeps it across a restart.

use g1::dbus::Value;

use crate::props::{self, Props, absent, prop, props, said, string};

const SERVICE: &str = "org.freedesktop.UPower.PowerProfiles";
const PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profiles {
    /// `power-saver`, `balanced` or `performance`.
    pub active: String,
    /// The ones this computer has, from saving to fast.
    pub available: Vec<String>,
    /// Why performance is held back, such as `lap-detected`; empty when it isn't.
    pub degraded: String,
}

impl Profiles {
    pub fn sample() -> Profiles {
        Profiles {
            active: "balanced".into(),
            available: ["power-saver", "balanced", "performance"]
                .map(Into::into)
                .to_vec(),
            degraded: String::new(),
        }
    }
}

/// A profile's name for people.
pub fn label(profile: &str) -> &str {
    match profile {
        "power-saver" => "Power saver",
        "balanced" => "Balanced",
        "performance" => "Performance",
        other => other,
    }
}

fn parse(all: &Props) -> Option<Profiles> {
    let available = match prop(all, "Profiles")? {
        Value::Array(_, items) => items
            .iter()
            .filter_map(|item| string(&props(item), "Profile"))
            .collect(),
        _ => return None,
    };
    Some(Profiles {
        active: string(all, "ActiveProfile")?,
        available,
        degraded: string(all, "PerformanceDegraded").unwrap_or_default(),
    })
}

/// The profiles, or `None` when the daemon isn't installed. Blocks, so apps call it off their UI
/// thread.
pub fn read() -> Result<Option<Profiles>, String> {
    let mut bus = props::system()?;
    let reply = bus.call(
        SERVICE,
        PATH,
        "org.freedesktop.DBus.Properties",
        "GetAll",
        &[Value::String(SERVICE.into())],
    );
    match reply {
        Ok(body) => body
            .first()
            .and_then(|all| parse(&props(all)))
            .map(Some)
            .ok_or_else(|| "The power profiles can't be read.".into()),
        Err(e) if absent(&e) => Ok(None),
        Err(e) => Err(said(&e)),
    }
}

pub fn set(profile: &str) -> Result<(), String> {
    let value = Value::String(profile.into());
    props::set(
        &mut props::system()?,
        SERVICE,
        PATH,
        SERVICE,
        "ActiveProfile",
        value,
    )
    .map_err(|e| said(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_daemons_properties() {
        let text = |s: &str| Value::String(s.into());
        let profile = |name: &str| {
            let entry = (
                text("Profile"),
                Value::Variant(Box::new(Value::String(name.into()))),
            );
            Value::Array("{sv}".into(), vec![Value::Entry(Box::new(entry))])
        };
        let mut all: Props = vec![
            ("ActiveProfile".into(), text("balanced")),
            (
                "Profiles".into(),
                Value::Array(
                    "a{sv}".into(),
                    vec![profile("power-saver"), profile("balanced")],
                ),
            ),
        ];
        let read = parse(&all).expect("profiles");
        assert_eq!(read.active, "balanced");
        assert_eq!(read.available, ["power-saver", "balanced"]);
        assert_eq!(read.degraded, "");
        all.remove(0);
        assert_eq!(parse(&all), None);
    }
}

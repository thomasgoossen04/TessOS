//! System tray support via `org.kde.StatusNotifierWatcher` over `g1::dbus`.

use g1::dbus::{Connection, Error, Kind, Value};
use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const WATCHER_IFACE: &str = "org.kde.StatusNotifierWatcher";
const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrayItem {
    /// Bus name or `service/path` identifier.
    pub(crate) id: String,
    pub(crate) service: String,
    pub(crate) path: String,
    pub(crate) title: String,
    /// A themed icon name (`IconName`).
    pub(crate) icon_name: String,
    /// The largest `IconPixmap`: width, height and ARGB32 bytes.
    pub(crate) pixmap: Option<(u32, u32, Vec<u8>)>,
    /// `Passive` items ask not to be shown.
    pub(crate) passive: bool,
    /// The `com.canonical.dbusmenu` object of the item's menu, if it has one.
    pub(crate) menu: Option<String>,
    /// The unique bus name that sends the item's signals.
    pub(crate) owner: String,
}

fn split_item(raw: &str, sender: &str) -> (String, String) {
    if raw.starts_with('/') {
        (sender.to_owned(), raw.to_owned())
    } else if let Some((service, rest)) = raw.split_once('/') {
        (service.to_owned(), format!("/{rest}"))
    } else {
        (raw.to_owned(), "/StatusNotifierItem".to_owned())
    }
}

fn read_prop(bus: &mut Connection, service: &str, path: &str, prop: &str) -> Option<Value> {
    let reply = bus
        .call(
            service,
            path,
            PROPS_IFACE,
            "Get",
            &[Value::String(ITEM_IFACE.into()), Value::String(prop.into())],
        )
        .ok()?;
    match reply.into_iter().next() {
        Some(Value::Variant(inner)) => Some(*inner),
        _ => None,
    }
}

fn read_string_prop(bus: &mut Connection, service: &str, path: &str, prop: &str) -> Option<String> {
    match read_prop(bus, service, path, prop)? {
        Value::String(text) | Value::Path(text) if !text.trim().is_empty() => {
            Some(text.trim().to_owned())
        }
        _ => None,
    }
}

/// The largest pixmap of an `a(iiay)` icon property.
fn largest_pixmap(value: Value) -> Option<(u32, u32, Vec<u8>)> {
    let Value::Array(_, pixmaps) = value else {
        return None;
    };
    pixmaps
        .into_iter()
        .filter_map(|pixmap| match pixmap {
            Value::Struct(fields) => match fields.as_slice() {
                [Value::I32(w), Value::I32(h), bytes] if *w > 0 && *h > 0 => {
                    let data = match bytes {
                        Value::Bytes(data) => data.clone(),
                        Value::Array(_, items) => items
                            .iter()
                            .filter_map(|b| match b {
                                Value::Byte(b) => Some(*b),
                                _ => None,
                            })
                            .collect(),
                        _ => return None,
                    };
                    Some((*w as u32, *h as u32, data))
                }
                _ => None,
            },
            _ => None,
        })
        .max_by_key(|(w, h, _)| w * h)
}

fn name_owner(bus: &mut Connection, service: &str) -> String {
    if service.starts_with(':') {
        return service.to_owned();
    }
    bus.call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
        &[Value::String(service.into())],
    )
    .ok()
    .and_then(|reply| match reply.into_iter().next() {
        Some(Value::String(owner)) => Some(owner),
        _ => None,
    })
    .unwrap_or_else(|| service.to_owned())
}

fn describe_item(bus: &mut Connection, raw: &str, sender: &str) -> TrayItem {
    let (service, path) = split_item(raw, sender);
    let title = read_string_prop(bus, &service, &path, "Title")
        .or_else(|| read_string_prop(bus, &service, &path, "Id"))
        .unwrap_or_else(|| service.rsplit('.').next().unwrap_or(&service).to_owned());
    let icon_name = read_string_prop(bus, &service, &path, "IconName").unwrap_or_default();
    let pixmap = if icon_name.is_empty() || tess_bar::icons::find_icon_file(&icon_name).is_none() {
        read_prop(bus, &service, &path, "IconPixmap").and_then(largest_pixmap)
    } else {
        None
    };
    let passive = read_string_prop(bus, &service, &path, "Status").as_deref() == Some("Passive");
    let menu = read_string_prop(bus, &service, &path, "Menu").filter(|menu| menu != "/");
    let owner = name_owner(bus, &service);
    let id = format!("{service}{path}");
    TrayItem {
        id,
        service,
        path,
        title,
        icon_name,
        pixmap,
        passive,
        menu,
        owner,
    }
}

/// How a click on a tray item is passed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Click {
    Primary,
    /// Opens the item's own menu when it has no `dbusmenu`.
    Context,
}

/// Activates a tray item at screen position `(x, y)`.
pub(crate) fn activate(service: &str, path: &str, click: Click, (x, y): (i32, i32)) {
    let Ok(mut bus) = Connection::session() else {
        return;
    };
    let method = match click {
        Click::Primary => "Activate",
        Click::Context => "ContextMenu",
    };
    let _ = bus.call(
        service,
        path,
        ITEM_IFACE,
        method,
        &[Value::I32(x), Value::I32(y)],
    );
}

/// Runs the tray watcher/client loop on a background thread and pushes updated item lists.
pub(crate) fn run(send: Sender<Vec<TrayItem>>, wake: impl Fn() + Send + 'static) {
    let Ok(mut bus) = Connection::session() else {
        return;
    };
    bus.call_timeout = Duration::from_secs(2);

    let is_owner = match bus.request_name(WATCHER_NAME) {
        Ok(()) => true,
        Err(Error::NameTaken { .. }) => false,
        Err(_) => return,
    };

    let mut items: BTreeMap<String, TrayItem> = BTreeMap::new();
    let _ = bus.add_match(
        "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged'",
    );

    let _ = bus.add_match("type='signal',interface='org.kde.StatusNotifierItem'");
    if !is_owner {
        let _ = bus.add_match("type='signal',interface='org.kde.StatusNotifierWatcher'");
        if let Ok(reply) = bus.call(
            WATCHER_NAME,
            WATCHER_PATH,
            PROPS_IFACE,
            "Get",
            &[
                Value::String(WATCHER_IFACE.into()),
                Value::String("RegisteredStatusNotifierItems".into()),
            ],
        ) && let Some(Value::Variant(inner)) = reply.first()
            && let Value::Array(_, entries) = inner.as_ref()
        {
            for entry in entries {
                if let Value::String(raw) = entry {
                    let item = describe_item(&mut bus, raw, "");
                    items.insert(item.id.clone(), item);
                }
            }
            let _ = send.send(items.values().cloned().collect());
            wake();
        }
    }

    loop {
        let Ok(msg) = bus.receive_timeout(Duration::from_secs(2)) else {
            continue;
        };
        let mut changed = false;

        if is_owner && msg.kind == Kind::Call && msg.path == WATCHER_PATH {
            match (msg.interface.as_str(), msg.member.as_str()) {
                (WATCHER_IFACE, "RegisterStatusNotifierItem") => {
                    if let Some(Value::String(raw)) = msg.body.first() {
                        let item = describe_item(&mut bus, raw.as_str(), &msg.sender);
                        let id = item.id.clone();
                        items.insert(id.clone(), item);
                        let _ = bus.reply(&msg, &[]);
                        let _ = bus.signal(
                            WATCHER_PATH,
                            WATCHER_IFACE,
                            "StatusNotifierItemRegistered",
                            &[Value::String(id)],
                        );
                        changed = true;
                    } else {
                        let _ = bus.reply_error(
                            &msg,
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            "expected service or path",
                        );
                    }
                }
                (WATCHER_IFACE, "RegisterStatusNotifierHost") => {
                    let _ = bus.reply(&msg, &[]);
                    let _ = bus.signal(
                        WATCHER_PATH,
                        WATCHER_IFACE,
                        "StatusNotifierHostRegistered",
                        &[],
                    );
                }
                (PROPS_IFACE, "Get") => {
                    let prop = match msg.body.get(1) {
                        Some(Value::String(name)) => name.as_str(),
                        _ => "",
                    };
                    match prop {
                        "RegisteredStatusNotifierItems" => {
                            let list: Vec<Value> =
                                items.keys().cloned().map(Value::String).collect();
                            let _ = bus.reply(
                                &msg,
                                &[Value::Variant(Box::new(Value::Array("s".into(), list)))],
                            );
                        }
                        "IsStatusNotifierHostRegistered" => {
                            let _ = bus.reply(&msg, &[Value::Variant(Box::new(Value::Bool(true)))]);
                        }
                        "ProtocolVersion" => {
                            let _ = bus.reply(&msg, &[Value::Variant(Box::new(Value::I32(0)))]);
                        }
                        _ => {
                            let _ = bus.reply_error(
                                &msg,
                                "org.freedesktop.DBus.Error.UnknownProperty",
                                "unknown property",
                            );
                        }
                    }
                }
                _ => {
                    let _ = bus.reply_error(
                        &msg,
                        "org.freedesktop.DBus.Error.UnknownMethod",
                        "unknown method",
                    );
                }
            }
        } else if msg.kind == Kind::Signal {
            match (msg.interface.as_str(), msg.member.as_str()) {
                ("org.freedesktop.DBus", "NameOwnerChanged") => {
                    if let [Value::String(name), _, Value::String(new_owner)] = msg.body.as_slice()
                        && new_owner.is_empty()
                    {
                        let before = items.len();
                        let removed: Vec<String> = items
                            .iter()
                            .filter(|(_, item)| item.service == *name || item.owner == *name)
                            .map(|(k, _)| k.clone())
                            .collect();
                        for key in &removed {
                            items.remove(key);
                            if is_owner {
                                let _ = bus.signal(
                                    WATCHER_PATH,
                                    WATCHER_IFACE,
                                    "StatusNotifierItemUnregistered",
                                    &[Value::String(key.clone())],
                                );
                            }
                        }
                        changed = items.len() != before;
                    }
                }
                (ITEM_IFACE, member) if member.starts_with("New") => {
                    let stale: Vec<(String, String, String)> = items
                        .values()
                        .filter(|item| item.owner == msg.sender || item.service == msg.sender)
                        .map(|item| (item.id.clone(), item.service.clone(), item.path.clone()))
                        .collect();
                    for (id, service, path) in stale {
                        let raw = format!("{service}{path}");
                        items.insert(id, describe_item(&mut bus, &raw, &service));
                        changed = true;
                    }
                }
                (WATCHER_IFACE, "StatusNotifierItemRegistered") if !is_owner => {
                    if let Some(Value::String(raw)) = msg.body.first() {
                        let item = describe_item(&mut bus, raw.as_str(), "");
                        items.insert(item.id.clone(), item);
                        changed = true;
                    }
                }
                (WATCHER_IFACE, "StatusNotifierItemUnregistered") if !is_owner => {
                    if let Some(Value::String(raw)) = msg.body.first() {
                        let before = items.len();
                        items.retain(|k, item| k.as_str() != raw.as_str() && item.service != *raw);
                        changed = items.len() != before;
                    }
                }
                _ => {}
            }
        }

        if changed {
            if send.send(items.values().cloned().collect()).is_err() {
                break;
            }
            wake();
        }
    }
}

/// Sample items for `--simulate`.
pub(crate) fn simulated_items() -> Vec<TrayItem> {
    ["Steam", "Discord"]
        .into_iter()
        .map(|title| TrayItem {
            id: format!(":1.{}/StatusNotifierItem", title.len()),
            service: format!(":1.{}", title.len()),
            path: "/StatusNotifierItem".into(),
            title: title.into(),
            icon_name: title.to_lowercase(),
            pixmap: None,
            passive: false,
            menu: None,
            owner: String::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_service_and_object_path() {
        assert_eq!(
            split_item("/StatusNotifierItem", ":1.42"),
            (":1.42".into(), "/StatusNotifierItem".into())
        );
        assert_eq!(
            split_item("org.example.App/org/ayatana/item", ":1.9"),
            ("org.example.App".into(), "/org/ayatana/item".into())
        );
        assert_eq!(
            split_item("org.example.App", ":1.9"),
            ("org.example.App".into(), "/StatusNotifierItem".into())
        );
    }
}

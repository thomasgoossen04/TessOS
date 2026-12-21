//! What other programs ask over D-Bus: the file picker of xdg-desktop-portal, which browsers and
//! sandboxed programs open, and `FileManager1`, which is behind "Show in folder". Each picker is a
//! window in a process of its own, so one that crashes answers as cancelled.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use g1::dbus::{Connection, Error, Kind, Message, Value};
use g1::ipc::Message as Wire;

use crate::pick::{Answer, Choice, Filter, Pick, Request};
use crate::{apps, paths};

const PORTAL: &str = "org.freedesktop.impl.portal.desktop.tessos";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
const MANAGER: &str = "org.freedesktop.FileManager1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

fn option<'a>(options: &'a [Value], name: &str) -> Option<&'a Value> {
    options.iter().find_map(|entry| match entry {
        Value::Entry(pair) => match &**pair {
            (Value::String(key), Value::Variant(value)) if key == name => Some(&**value),
            _ => None,
        },
        _ => None,
    })
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn flag(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(true)))
}

fn items(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(_, items)) => items,
        _ => &[],
    }
}

/// A path as bytes that end in a NUL.
fn path(value: Option<&Value>) -> String {
    match value {
        Some(Value::Bytes(bytes)) => String::from_utf8_lossy(bytes)
            .trim_end_matches('\0')
            .to_owned(),
        _ => String::new(),
    }
}

/// `(sa(us))`: a name, and globs marked 0 or MIME types marked 1.
fn filter(value: &Value) -> Option<Filter> {
    let Value::Struct(fields) = value else {
        return None;
    };
    let [Value::String(name), Value::Array(_, rules)] = fields.as_slice() else {
        return None;
    };
    let mut filter = Filter {
        name: name.clone(),
        globs: Vec::new(),
        mimes: Vec::new(),
    };
    for rule in rules {
        if let Value::Struct(rule) = rule {
            match rule.as_slice() {
                [Value::U32(0), Value::String(glob)] => filter.globs.push(glob.clone()),
                [Value::U32(1), Value::String(mime)] => filter.mimes.push(mime.clone()),
                _ => {}
            }
        }
    }
    Some(filter)
}

fn filter_value(filter: &Filter) -> Value {
    let rule = |kind: u32, text: &String| {
        Value::Struct(vec![Value::U32(kind), Value::String(text.clone())])
    };
    let mut rules: Vec<Value> = filter.globs.iter().map(|g| rule(0, g)).collect();
    rules.extend(filter.mimes.iter().map(|m| rule(1, m)));
    Value::Struct(vec![
        Value::String(filter.name.clone()),
        Value::Array("(us)".into(), rules),
    ])
}

fn choice(value: &Value) -> Option<Choice> {
    let Value::Struct(fields) = value else {
        return None;
    };
    let [
        Value::String(id),
        Value::String(label),
        Value::Array(_, options),
        Value::String(value),
    ] = fields.as_slice()
    else {
        return None;
    };
    let options = options
        .iter()
        .filter_map(|o| match o {
            Value::Struct(pair) => match pair.as_slice() {
                [Value::String(id), Value::String(label)] => Some((id.clone(), label.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect();
    Some(Choice {
        id: id.clone(),
        label: label.clone(),
        options,
        value: value.clone(),
    })
}

/// Reads the call of a program that wants a file; none when it isn't one.
fn request(member: &str, body: &[Value]) -> Option<Request> {
    let [
        Value::Path(_),
        Value::String(_),
        Value::String(_),
        Value::String(title),
        Value::Array(_, options),
    ] = body
    else {
        return None;
    };
    let option = |name| option(options, name);
    let pick = match member {
        "OpenFile" if flag(option("directory")) => Pick::Folder,
        "OpenFile" => Pick::Open,
        "SaveFile" => Pick::Save,
        "SaveFiles" => Pick::SaveAll,
        _ => return None,
    };
    let mut filters: Vec<Filter> = items(option("filters")).iter().filter_map(filter).collect();
    let first = option("current_filter").and_then(filter);
    let chosen = match first {
        Some(first) => filters.iter().position(|f| *f == first).unwrap_or_else(|| {
            filters.insert(0, first);
            0
        }),
        None => 0,
    };
    let current = path(option("current_file"));
    let current = Path::new(&current);
    let mut folder = path(option("current_folder"));
    let mut name = text(option("current_name"));
    if let (Some(dir), Some(file)) = (current.parent(), current.file_name()) {
        folder = dir.to_string_lossy().into_owned();
        name = file.to_string_lossy().into_owned();
    }
    Some(Request {
        pick,
        title: title.clone(),
        // The underscore marks the letter of a shortcut.
        accept: text(option("accept_label")).replace('_', ""),
        multiple: flag(option("multiple")),
        // Only a name: a program must not choose the folder with it.
        name: name.rsplit('/').next().unwrap_or_default().to_owned(),
        folder,
        filters,
        filter: chosen as u64,
        choices: items(option("choices")).iter().filter_map(choice).collect(),
        files: items(option("files"))
            .iter()
            .map(|f| path(Some(f)))
            .collect(),
    })
}

/// What the program gets back.
fn response(request: &Request, answer: Option<Answer>) -> Vec<Value> {
    let entry = |key: &str, value: Value| {
        let value = Value::Variant(Box::new(value));
        Value::Entry(Box::new((Value::String(key.into()), value)))
    };
    let Some(answer) = answer.filter(|a| !a.files.is_empty()) else {
        return vec![Value::U32(1), Value::Array("{sv}".into(), Vec::new())];
    };
    let uris = answer.files.iter().map(|f| Value::String(f.clone()));
    let mut results = vec![entry("uris", Value::Array("s".into(), uris.collect()))];
    if let Some(filter) = request.filters.get(answer.filter as usize) {
        results.push(entry("current_filter", filter_value(filter)));
    }
    if !answer.choices.is_empty() {
        let pairs = answer
            .choices
            .into_iter()
            .map(|(id, value)| Value::Struct(vec![Value::String(id), Value::String(value)]));
        results.push(entry(
            "choices",
            Value::Array("(ss)".into(), pairs.collect()),
        ));
    }
    if matches!(request.pick, Pick::Open) {
        results.push(entry("writable", Value::Bool(true)));
    }
    vec![Value::U32(0), Value::Array("{sv}".into(), results)]
}

struct Picker {
    call: Message,
    /// The object through which the program can close the window.
    handle: String,
    request: Request,
    window: Child,
}

fn open(request: &Request) -> std::io::Result<Child> {
    let mut window = Command::new(std::env::current_exe()?)
        .arg("--picker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = window.stdin.take() {
        stdin.write_all(&request.to_bytes())?;
    }
    Ok(window)
}

fn answer(window: &mut Child) -> Option<Answer> {
    let mut bytes = Vec::new();
    window.stdout.take()?.read_to_end(&mut bytes).ok()?;
    Answer::from_bytes(&bytes).ok()
}

/// Serves the file picker until the session ends.
pub(crate) fn serve_pickers() -> Result<(), Error> {
    let mut bus = Connection::session()?;
    bus.request_name(PORTAL)?;
    let mut open_pickers: Vec<Picker> = Vec::new();
    loop {
        let call = if open_pickers.is_empty() {
            Some(bus.receive()?)
        } else {
            match bus.receive_timeout(Duration::from_millis(80)) {
                Err(Error::Timeout) => None,
                call => Some(call?),
            }
        };
        let mut waiting = Vec::new();
        for mut picker in open_pickers {
            if matches!(picker.window.try_wait(), Ok(None)) {
                waiting.push(picker);
            } else {
                let answer = answer(&mut picker.window);
                bus.reply(&picker.call, &response(&picker.request, answer))?;
            }
        }
        open_pickers = waiting;
        let Some(call) = call.filter(|c| c.kind == Kind::Call) else {
            continue;
        };
        match (call.interface.as_str(), call.member.as_str()) {
            (CHOOSER, member) if call.path == PORTAL_PATH => {
                match (request(member, &call.body), call.body.first()) {
                    (Some(request), Some(Value::Path(handle))) => match open(&request) {
                        Ok(window) => open_pickers.push(Picker {
                            handle: handle.clone(),
                            call,
                            request,
                            window,
                        }),
                        Err(e) => bus.reply_error(
                            &call,
                            "org.freedesktop.DBus.Error.Failed",
                            &e.to_string(),
                        )?,
                    },
                    _ => refuse(&mut bus, &call)?,
                }
            }
            (REQUEST, "Close") => {
                for picker in open_pickers.iter_mut().filter(|p| p.handle == call.path) {
                    let _ = picker.window.kill();
                }
                bus.reply(&call, &[])?;
            }
            _ => common(&mut bus, &call, CHOOSER)?,
        }
    }
}

fn refuse(bus: &mut Connection, call: &Message) -> Result<(), Error> {
    bus.reply_error(
        call,
        "org.freedesktop.DBus.Error.InvalidArgs",
        "the arguments don't fit the call",
    )
}

/// The calls every service answers. `interface` is ours, which has a version.
fn common(bus: &mut Connection, call: &Message, interface: &str) -> Result<(), Error> {
    let version = || Value::Variant(Box::new(Value::U32(4)));
    match (
        call.interface.as_str(),
        call.member.as_str(),
        call.body.as_slice(),
    ) {
        ("org.freedesktop.DBus.Peer", "Ping", _) => bus.reply(call, &[]),
        ("org.freedesktop.DBus.Introspectable", "Introspect", _) => bus.reply(
            call,
            &[Value::String(format!(
                "<node><interface name=\"{interface}\"/></node>"
            ))],
        ),
        (PROPERTIES, "Get", [_, Value::String(name)]) if name == "version" => {
            bus.reply(call, &[version()])
        }
        (PROPERTIES, "GetAll", _) => {
            let entry = Value::Entry(Box::new((Value::String("version".into()), version())));
            bus.reply(call, &[Value::Array("{sv}".into(), vec![entry])])
        }
        _ => bus.reply_error(
            call,
            "org.freedesktop.DBus.Error.UnknownMethod",
            "unknown method",
        ),
    }
}

/// Serves "Show in folder" until the session ends.
pub(crate) fn serve_manager() -> Result<(), Error> {
    let mut bus = Connection::session()?;
    bus.request_name(MANAGER)?;
    loop {
        let call = bus.receive()?;
        if call.kind != Kind::Call {
            continue;
        }
        if call.interface != MANAGER {
            common(&mut bus, &call, MANAGER)?;
            continue;
        }
        let files: Vec<PathBuf> = items(call.body.first())
            .iter()
            .filter_map(|v| paths::from_uri(&text(Some(v))))
            .collect();
        match call.member.as_str() {
            "ShowFolders" => {
                for dir in files.iter().take(8) {
                    let _ = apps::window(dir);
                }
            }
            "ShowItems" | "ShowItemProperties" => {
                let _ = apps::show(&files);
            }
            _ => {
                refuse(&mut bus, &call)?;
                continue;
            }
        }
        bus.reply(&call, &[])?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, value: Value) -> Value {
        let value = Value::Variant(Box::new(value));
        Value::Entry(Box::new((Value::String(key.into()), value)))
    }

    fn body(options: Vec<Value>) -> Vec<Value> {
        vec![
            Value::Path("/request/1".into()),
            Value::String("app".into()),
            Value::String(String::new()),
            Value::String("Open a picture".into()),
            Value::Array("{sv}".into(), options),
        ]
    }

    #[test]
    fn reads_what_a_program_wants() {
        let pictures = Filter {
            name: "Pictures".into(),
            globs: vec!["*.png".into()],
            mimes: vec!["image/*".into()],
        };
        let filters = Value::Array("(sa(us))".into(), vec![filter_value(&pictures)]);
        let wanted = request(
            "OpenFile",
            &body(vec![
                entry("multiple", Value::Bool(true)),
                entry("accept_label", Value::String("_Upload".into())),
                entry("filters", filters),
                entry("current_folder", Value::Bytes(b"/srv\0".to_vec())),
            ]),
        )
        .expect("a request");
        assert!(matches!(wanted.pick, Pick::Open) && wanted.multiple);
        assert_eq!(wanted.accept, "Upload");
        assert_eq!(wanted.folder, "/srv");
        assert_eq!(wanted.filters, [pictures]);
        let copy = Request::from_bytes(&wanted.to_bytes());
        assert_eq!(copy.expect("the same"), wanted);
    }

    #[test]
    fn a_suggested_name_never_names_a_folder() {
        let name = Value::String("../../.bashrc".into());
        let wanted = request("SaveFile", &body(vec![entry("current_name", name)]));
        assert_eq!(wanted.expect("a request").name, ".bashrc");
        assert!(request("SaveFile", &[]).is_none());
        assert!(request("Nonsense", &body(vec![])).is_none());
    }

    #[test]
    fn a_closed_window_is_a_cancel() {
        let wanted = request("OpenFile", &body(vec![])).expect("a request");
        assert_eq!(response(&wanted, None)[0], Value::U32(1));
        let picked = Answer {
            files: vec!["file:///a".into()],
            ..Default::default()
        };
        assert_eq!(response(&wanted, Some(picked))[0], Value::U32(0));
    }
}

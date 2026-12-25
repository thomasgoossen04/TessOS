//! The polkit agent: polkit asks it who is there when a program wants administrator rights. The
//! process that stays never opens a window, whose graphics memory would stay with it. Each request
//! gets a process of its own, one after the other.

use std::collections::VecDeque;
use std::io::{BufRead, Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use g1::app::{DeJson, SerJson};
use g1::dbus::{Connection, Error, Kind, Message, Value};

use crate::view::{self, View};

const POLKIT: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_INTERFACE: &str = "org.freedesktop.PolicyKit1.Authority";
const AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const PATH: &str = "/org/tessos/Auth";
/// The agent that desktops set up by an older TessOS start as well.
const OTHER: &str = "hyprpolkitagent";
/// How long polkit may take to start with the session.
const START: Duration = Duration::from_secs(20);

/// What the window shows of a request.
#[derive(Debug, Clone, Default, PartialEq, DeJson, SerJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Request {
    pub message: String,
    /// The command that wants the rights, if polkit knows it.
    pub command: String,
    pub cookie: String,
    /// The accounts whose password will do.
    pub users: Vec<String>,
}

struct Waiting {
    call: Message,
    request: Request,
}

fn text(value: &Value) -> Option<&str> {
    match value {
        Value::String(text) => Some(text),
        _ => None,
    }
}

/// `value` of `key` in a dictionary.
fn entry<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Array(_, entries) = value else {
        return None;
    };
    entries.iter().find_map(|entry| match entry {
        Value::Entry(pair) if text(&pair.0) == Some(key) => Some(match &pair.1 {
            Value::Variant(value) => value,
            value => value,
        }),
        _ => None,
    })
}

/// The accounts in polkit's identities. It names the members of a group one by one.
fn uids(identities: &Value) -> Vec<u32> {
    let Value::Array(_, identities) = identities else {
        return Vec::new();
    };
    identities
        .iter()
        .filter_map(|identity| match identity {
            Value::Struct(parts) => match &parts[..] {
                [kind, details] if text(kind) == Some("unix-user") => match entry(details, "uid") {
                    Some(Value::U32(uid)) => Some(*uid),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect()
}

impl Request {
    fn read(body: &[Value], name: impl Fn(u32) -> Option<String>) -> Option<Request> {
        let [_action, message, _icon, details, cookie, identities] = body else {
            return None;
        };
        let detail = |key| entry(details, key).and_then(text).unwrap_or_default();
        let command = match detail("command_line") {
            "" => detail("program"),
            command => command,
        };
        Some(Request {
            message: text(message)?.into(),
            command: command.into(),
            cookie: text(cookie)?.into(),
            users: uids(identities).into_iter().filter_map(name).collect(),
        })
    }
}

/// `getent` knows accounts from other places than `/etc/passwd` too.
fn name(uid: u32) -> Option<String> {
    let output = Command::new("getent")
        .args(["passwd", &uid.to_string()])
        .output()
        .ok()?;
    let line = String::from_utf8(output.stdout).ok()?;
    Some(line.split(':').next()?.to_owned()).filter(|name| !name.is_empty())
}

/// Tells polkit that this is the agent of the session. Returns polkit's address on the bus.
fn register(bus: &mut Connection) -> Result<String, Error> {
    let session = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    let id = Value::Entry(Box::new((
        Value::String("session-id".into()),
        Value::Variant(Box::new(Value::String(session))),
    )));
    let subject = Value::Struct(vec![
        Value::String("unix-session".into()),
        Value::Array("{sv}".into(), vec![id]),
    ]);
    let locale = std::env::var("LANG").unwrap_or_else(|_| "C".into());
    bus.call(
        POLKIT,
        AUTHORITY,
        AUTHORITY_INTERFACE,
        "RegisterAuthenticationAgent",
        &[subject, Value::String(locale), Value::String(PATH.into())],
    )?;
    let owner = bus.call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
        &[Value::String(POLKIT.into())],
    )?;
    let owner = owner.first().and_then(text).ok_or(Error::Invalid)?;
    Ok(owner.into())
}

/// Registers, in place of another agent if there is one.
fn take_over(bus: &mut Connection) -> Result<String, String> {
    let end = Instant::now() + START;
    loop {
        let error = match register(bus) {
            Ok(owner) => return Ok(owner),
            Err(error) => error,
        };
        if Instant::now() > end {
            return Err(format!("polkit doesn't take this agent: {error}"));
        }
        if matches!(&error, Error::Remote { message, .. } if message.contains("already exists")) {
            let uid = Command::new("id").arg("-u").output();
            let uid = uid.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
            if let Ok(uid) = uid {
                drop(
                    Command::new("pkill")
                        .args(["-x", "-U", &uid, OTHER])
                        .status(),
                );
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Answers polkit for as long as the session lasts.
pub(crate) fn serve() -> Result<(), String> {
    let mut bus = Connection::system().map_err(|e| e.to_string())?;
    bus.add_match(&format!(
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{POLKIT}'"
    ))
    .map_err(|e| e.to_string())?;
    let mut polkit = take_over(&mut bus)?;
    let mut waiting: VecDeque<Waiting> = VecDeque::new();
    let mut window: Option<Child> = None;
    loop {
        let wait = if waiting.is_empty() {
            Duration::from_secs(3600)
        } else {
            Duration::from_millis(50)
        };
        match bus.receive_timeout(wait) {
            Err(Error::Timeout) => {}
            Err(error) => return Err(error.to_string()),
            Ok(message) if message.kind == Kind::Signal => {
                let new = message.body.get(2).and_then(text).unwrap_or_default();
                if message.member == "NameOwnerChanged" && !new.is_empty() && new != polkit {
                    // A polkit that has restarted knows no agent and no request.
                    close(&mut window);
                    waiting.clear();
                    polkit = take_over(&mut bus)?;
                }
            }
            Ok(call) if call.kind == Kind::Call => {
                let known = call.sender == polkit && call.path == PATH && call.interface == AGENT;
                match call.member.as_str() {
                    "BeginAuthentication" if known => match Request::read(&call.body, name) {
                        Some(request) if !request.users.is_empty() => {
                            waiting.push_back(Waiting { call, request });
                        }
                        _ => refuse(&mut bus, &call, "Failed", "Nobody can be asked"),
                    },
                    "CancelAuthentication" if known => {
                        let cookie = call.body.first().and_then(text);
                        let at = waiting
                            .iter()
                            .position(|w| Some(w.request.cookie.as_str()) == cookie);
                        if let Some(waiting) = at.and_then(|at| {
                            if at == 0 {
                                close(&mut window);
                            }
                            waiting.remove(at)
                        }) {
                            refuse(&mut bus, &waiting.call, "Cancelled", "The program gave up");
                        }
                        drop(bus.reply(&call, &[]));
                    }
                    _ => refuse(&mut bus, &call, "Failed", "This is only for polkit"),
                }
            }
            Ok(_) => {}
        }
        let ended = window
            .as_mut()
            .and_then(|child| child.try_wait().transpose())
            .map(|status| status.is_ok_and(|status| status.success()));
        if let Some(agreed) = ended {
            window = None;
            if let Some(done) = waiting.pop_front() {
                if agreed {
                    drop(bus.reply(&done.call, &[]));
                } else {
                    refuse(&mut bus, &done.call, "Cancelled", "The owner said no");
                }
            }
        }
        if window.is_none()
            && let Some(next) = waiting.front()
        {
            match open(&next.request) {
                Ok(child) => window = Some(child),
                Err(error) => {
                    if let Some(next) = waiting.pop_front() {
                        refuse(&mut bus, &next.call, "Failed", &error);
                    }
                }
            }
        }
    }
}

fn refuse(bus: &mut Connection, call: &Message, error: &str, why: &str) {
    drop(bus.reply_error(call, &format!("{POLKIT}.Error.{error}"), why));
}

fn close(window: &mut Option<Child>) {
    if let Some(mut child) = window.take() {
        drop(child.kill());
        drop(child.wait());
    }
}

/// Runs [`ask`] in a process of its own.
fn open(request: &Request) -> Result<Child, String> {
    let failed = |e: std::io::Error| format!("can't open the window: {e}");
    let program = std::env::current_exe().map_err(failed)?;
    let mut child = Command::new(program)
        .arg("polkit")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(failed)?;
    // The input stays open with the child, as the window closes when it ends.
    if let Some(stdin) = &mut child.stdin {
        drop(writeln!(stdin, "{}", request.serialize_json()));
    }
    Ok(child)
}

/// Asks for the password of the request on stdin. Returns whether polkit took it.
pub(crate) fn ask() -> Result<bool, String> {
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let request: Request = DeJson::deserialize_json(&line).map_err(|e| e.to_string())?;
    // `try_wait` in `serve` leaves the input open. It ends with that process.
    std::thread::spawn(|| {
        drop(std::io::stdin().lock().read(&mut [0]));
        std::process::exit(1);
    });
    let me = std::env::var("USER").unwrap_or_default();
    view::show(View::of_polkit(request, &me)?, false).map(|answer| answer.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(text: &str) -> Value {
        Value::String(text.into())
    }

    fn pair(key: &str, value: Value) -> Value {
        Value::Entry(Box::new((string(key), value)))
    }

    #[test]
    fn a_request_is_read_from_polkit() {
        let user = |uid| {
            let uid = pair("uid", Value::Variant(Box::new(Value::U32(uid))));
            Value::Struct(vec![
                string("unix-user"),
                Value::Array("{sv}".into(), vec![uid]),
            ])
        };
        let group = Value::Struct(vec![
            string("unix-group"),
            Value::Array("{sv}".into(), Vec::new()),
        ]);
        let mut body = vec![
            string("org.freedesktop.policykit.exec"),
            string("Authentication is needed"),
            string(""),
            Value::Array(
                "{ss}".into(),
                vec![
                    pair("program", string("/usr/bin/id")),
                    pair("command_line", string("/usr/bin/id -u")),
                ],
            ),
            string("7-abc"),
            Value::Array("(sa{sv})".into(), vec![user(1000), group, user(7), user(0)]),
        ];
        let name = |uid| match uid {
            1000 => Some("alex".into()),
            0 => Some("root".into()),
            _ => None,
        };
        let request = Request::read(&body, name).expect("a request");
        assert_eq!(request.users, ["alex", "root"]);
        assert_eq!(request.command, "/usr/bin/id -u");
        assert_eq!(request.cookie, "7-abc");
        let line = request.serialize_json();
        assert!(!line.contains('\n'));
        let read: Request = DeJson::deserialize_json(&line).expect("json");
        assert_eq!(read, request);
        body.pop();
        assert_eq!(Request::read(&body, name), None);
    }
}

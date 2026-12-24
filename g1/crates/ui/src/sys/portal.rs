//! File dialogs on Linux, through the desktop portal's `org.freedesktop.portal.FileChooser`. Each
//! dialog has a thread and a bus connection of its own. The call that opens it returns the path of
//! a request object, whose `Response` signal is the answer.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use g1_core::Rng;
use g1_dbus::{Connection, Kind, Message, Value};

use crate::cx::Waker;
use crate::dialog::{
    Answer, DialogError, FileDialog, FileDialogHandle, FileDialogKind, FileFilter,
};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";
const BUS: &str = "org.freedesktop.DBus";

/// How often a dialog's thread looks whether its handle was dropped.
const DROP_CHECK: Duration = Duration::from_millis(100);

pub(crate) fn open_dialog(dialog: FileDialog, parent: String, waker: Waker) -> FileDialogHandle {
    open_on(Connection::session, dialog, parent, waker)
}

fn open_on(
    connect: impl FnOnce() -> g1_dbus::Result<Connection> + Send + 'static,
    dialog: FileDialog,
    parent: String,
    waker: Waker,
) -> FileDialogHandle {
    let (sender, answer) = std::sync::mpsc::channel();
    let dropped = Arc::new(AtomicBool::new(false));
    let (flag, wake) = (dropped.clone(), waker.clone());
    let thread = std::thread::Builder::new()
        .name("file dialog".into())
        .spawn(move || {
            let answer = connect()
                .map_err(unavailable)
                .and_then(|bus| choose(bus, &dialog, &parent, &flag));
            let _ = sender.send(answer);
            wake.wake();
        });
    match thread {
        Ok(_) => FileDialogHandle {
            answer: Some(answer),
            dropped,
        },
        Err(error) => {
            waker.wake();
            FileDialogHandle::failed(unavailable(error))
        }
    }
}

fn unavailable(error: impl std::fmt::Display) -> DialogError {
    DialogError::Unavailable {
        message: error.to_string(),
    }
}

fn failed(message: impl std::fmt::Display) -> DialogError {
    DialogError::Failed {
        message: message.to_string(),
    }
}

/// Opens the dialog and waits for the user, or until `dropped` is set.
fn choose(mut bus: Connection, dialog: &FileDialog, parent: &str, dropped: &AtomicBool) -> Answer {
    let request = request(&mut bus, dialog, parent).map_err(unavailable)?;
    loop {
        if dropped.load(Ordering::Acquire) {
            let _ = bus.call(PORTAL, &request, REQUEST, "Close", &[]);
            return Ok(None);
        }
        let message = match bus.receive_timeout(DROP_CHECK) {
            Ok(message) => message,
            Err(g1_dbus::Error::Timeout) => continue,
            Err(error) => return Err(failed(error)),
        };
        if message.kind != Kind::Signal {
            continue;
        }
        if message.interface == REQUEST && message.member == "Response" && message.path == request {
            return answer(&message.body);
        }
        if portal_stopped(&message) {
            return Err(failed("the desktop portal stopped"));
        }
    }
}

/// Makes the call that opens the dialog and returns the path of its request object. The answer can
/// follow at once, so the subscription to it comes first, for the path the portal documents;
/// portals older than 0.9 pick another.
fn request(bus: &mut Connection, dialog: &FileDialog, parent: &str) -> g1_dbus::Result<String> {
    let mut rng = Rng::from_entropy();
    let token = format!("g1_{:016x}{:016x}", rng.u64(), rng.u64());
    let sender = bus.unique_name().trim_start_matches(':').replace('.', "_");
    let expected = format!("{PORTAL_PATH}/request/{sender}/{token}");
    subscribe(bus, &expected)?;
    bus.add_match(&format!(
        "type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{PORTAL}'"
    ))?;
    let method = match dialog.kind {
        FileDialogKind::SaveFile => "SaveFile",
        FileDialogKind::OpenFile | FileDialogKind::OpenFiles | FileDialogKind::OpenFolder => {
            "OpenFile"
        }
    };
    let arguments = [
        Value::String(parent.into()),
        Value::String(dialog.title.clone()),
        Value::Array("{sv}".into(), options(dialog, token)),
    ];
    let reply = bus.call(PORTAL, PORTAL_PATH, FILE_CHOOSER, method, &arguments)?;
    let [Value::Path(path)] = reply.as_slice() else {
        return Err(g1_dbus::Error::Invalid);
    };
    if *path != expected {
        subscribe(bus, path)?;
    }
    Ok(path.clone())
}

fn subscribe(bus: &mut Connection, path: &str) -> g1_dbus::Result<()> {
    bus.add_match(&format!(
        "type='signal',sender='{PORTAL}',interface='{REQUEST}',member='Response',path='{path}'"
    ))
}

fn options(dialog: &FileDialog, token: String) -> Vec<Value> {
    let mut options = vec![option("handle_token", Value::String(token))];
    if !dialog.accept_label.is_empty() {
        let label = Value::String(dialog.accept_label.clone());
        options.push(option("accept_label", label));
    }
    if let Some(folder) = &dialog.start_folder {
        options.push(option("current_folder", Value::Bytes(folder_bytes(folder))));
    }
    match dialog.kind {
        FileDialogKind::OpenFile => {}
        FileDialogKind::OpenFiles => options.push(option("multiple", Value::Bool(true))),
        FileDialogKind::OpenFolder => options.push(option("directory", Value::Bool(true))),
        FileDialogKind::SaveFile if dialog.file_name.is_empty() => {}
        FileDialogKind::SaveFile => {
            let name = Value::String(dialog.file_name.clone());
            options.push(option("current_name", name));
        }
    }
    if !dialog.filters.is_empty() && dialog.kind != FileDialogKind::OpenFolder {
        let filters = dialog.filters.iter().map(filter).collect();
        options.push(option("filters", Value::Array("(sa(us))".into(), filters)));
    }
    options
}

fn option(name: &str, value: Value) -> Value {
    Value::Entry(Box::new((
        Value::String(name.into()),
        Value::Variant(Box::new(value)),
    )))
}

/// The path in the file system's encoding, ended by a NUL byte.
fn folder_bytes(folder: &Path) -> Vec<u8> {
    let absolute = std::path::absolute(folder).unwrap_or_else(|_| folder.into());
    let mut bytes = absolute.into_os_string().into_vec();
    bytes.push(0);
    bytes
}

fn filter(filter: &FileFilter) -> Value {
    let rule = |kind: u32, text: &String| {
        Value::Struct(vec![Value::U32(kind), Value::String(text.clone())])
    };
    let globs = filter.patterns.iter().map(|text| rule(0, text));
    let mime_types = filter.mime_types.iter().map(|text| rule(1, text));
    Value::Struct(vec![
        Value::String(filter.name.clone()),
        Value::Array("(us)".into(), globs.chain(mime_types).collect()),
    ])
}

/// Whether a `NameOwnerChanged` says that nobody has the portal's name any more.
fn portal_stopped(message: &Message) -> bool {
    message.sender == BUS
        && message.member == "NameOwnerChanged"
        && matches!(message.body.as_slice(),
            [Value::String(name), _, Value::String(owner)] if name == PORTAL && owner.is_empty())
}

fn answer(response: &[Value]) -> Answer {
    let [Value::U32(code), Value::Array(_, results)] = response else {
        return Err(failed("the desktop portal sent an invalid response"));
    };
    match code {
        0 => {}
        1 => return Ok(None),
        _ => return Err(failed("the desktop portal ended it")),
    }
    let paths = uris(results).into_iter().map(|uri| {
        path_of(uri).ok_or_else(|| failed(format!("the desktop portal returned `{uri}`")))
    });
    let paths: Vec<PathBuf> = paths.collect::<Result<_, _>>()?;
    if paths.is_empty() {
        return Err(failed("the desktop portal returned no files"));
    }
    Ok(Some(paths))
}

fn uris(results: &[Value]) -> Vec<&str> {
    let mut uris = Vec::new();
    for result in results {
        if let Value::Entry(entry) = result
            && let (Value::String(name), Value::Variant(value)) = &**entry
            && name == "uris"
            && let Value::Array(_, items) = &**value
        {
            uris.extend(items.iter().filter_map(|item| match item {
                Value::String(uri) => Some(uri.as_str()),
                _ => None,
            }));
        }
    }
    uris
}

/// The path a `file://` URI of this machine names, byte for byte.
fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let mut path = Vec::with_capacity(rest.len());
    let mut bytes = rest.bytes();
    while let Some(byte) = bytes.next() {
        path.push(match byte {
            b'%' => hex_digit(bytes.next()?)? * 16 + hex_digit(bytes.next()?)?,
            byte => byte,
        });
    }
    (!path.contains(&0)).then(|| OsString::from_vec(path).into())
}

fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::os::unix::ffi::OsStrExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::{Receiver, channel};
    use std::thread::JoinHandle;

    use super::*;

    const WAIT: Duration = Duration::from_secs(10);

    /// A bus of its own that starts no services, so that no test can reach the real portal.
    struct Bus {
        daemon: Child,
        address: String,
        folder: PathBuf,
    }

    impl Bus {
        /// `None` where `dbus-daemon` isn't installed.
        fn start() -> Option<Bus> {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("g1-dialog-{}-{count}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).expect("a temporary folder");
            let config = folder.join("bus.conf");
            let rules = format!(
                "<busconfig><type>session</type><listen>unix:dir={}</listen>\
                 <policy context='default'>\
                 <allow send_destination='*' eavesdrop='true'/><allow eavesdrop='true'/>\
                 <allow own='*'/></policy></busconfig>",
                folder.display()
            );
            std::fs::write(&config, rules).expect("the bus configuration");
            let daemon = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--nopidfile", "--print-address"])
                .stdout(Stdio::piped())
                .spawn();
            let mut daemon = match daemon {
                Ok(daemon) => daemon,
                Err(_) => {
                    let _ = std::fs::remove_dir_all(&folder);
                    return None;
                }
            };
            let mut address = String::new();
            let stdout = daemon.stdout.take().expect("the output is piped");
            BufReader::new(stdout)
                .read_line(&mut address)
                .expect("the address of the bus");
            Some(Bus {
                daemon,
                address: address.trim().into(),
                folder,
            })
        }

        fn connect(&self) -> Connection {
            Connection::connect(&self.address).expect("a connection to the bus")
        }

        /// Takes the portal's name and hands the first call to `serve`, on a thread.
        fn portal<T: Send + 'static>(
            &self,
            serve: impl FnOnce(&mut Connection, Message) -> T + Send + 'static,
        ) -> JoinHandle<T> {
            let mut bus = self.connect();
            bus.request_name(PORTAL).expect("the portal's name");
            std::thread::spawn(move || {
                let call = next_call(&mut bus);
                assert_eq!(call.path, PORTAL_PATH);
                assert_eq!(call.interface, FILE_CHOOSER);
                serve(&mut bus, call)
            })
        }

        fn open(&self, dialog: FileDialog) -> Opened {
            let address = self.address.clone();
            open(move || Connection::connect(&address), dialog)
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    struct Opened {
        handle: FileDialogHandle,
        woken: Receiver<()>,
    }

    impl Opened {
        fn answer(mut self) -> Answer {
            self.woken.recv_timeout(WAIT).expect("the answer wakes");
            let answer = self.handle.poll().expect("an answer after the wake");
            assert!(self.handle.poll().is_none(), "the answer comes once");
            answer
        }
    }

    fn open(
        connect: impl FnOnce() -> g1_dbus::Result<Connection> + Send + 'static,
        dialog: FileDialog,
    ) -> Opened {
        let (wake, woken) = channel();
        let waker = Waker::new(move || {
            let _ = wake.send(());
        });
        Opened {
            handle: open_on(connect, dialog, "wayland:abc".into(), waker),
            woken,
        }
    }

    fn next_call(bus: &mut Connection) -> Message {
        loop {
            let message = bus.receive_timeout(WAIT).expect("a call");
            if message.kind == Kind::Call {
                return message;
            }
        }
    }

    fn option_of<'a>(call: &'a Message, name: &str) -> Option<&'a Value> {
        let [_, _, Value::Array(_, options)] = call.body.as_slice() else {
            panic!("not the arguments of a file chooser: {:?}", call.body);
        };
        options.iter().find_map(|option| match option {
            Value::Entry(entry) => match &**entry {
                (Value::String(key), Value::Variant(value)) if key == name => Some(&**value),
                _ => None,
            },
            _ => None,
        })
    }

    /// The request path that the portal documentation derives from the caller and its token.
    fn documented_path(call: &Message) -> String {
        let Some(Value::String(token)) = option_of(call, "handle_token") else {
            panic!("no handle_token");
        };
        let sender = call.sender[1..].replace('.', "_");
        format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
    }

    fn accept(bus: &mut Connection, call: &Message, path: &str) {
        bus.reply(call, &[Value::Path(path.into())]).expect("reply");
    }

    fn respond(bus: &mut Connection, path: &str, code: u32, uris: &[&str]) {
        let uris = uris.iter().map(|&uri| Value::String(uri.into())).collect();
        let results = vec![option("uris", Value::Array("s".into(), uris))];
        let body = [Value::U32(code), Value::Array("{sv}".into(), results)];
        bus.signal(path, REQUEST, "Response", &body)
            .expect("signal");
    }

    /// The answer to a portal that responds with `code` and `uris` as soon as it has replied.
    fn answer_to(dialog: FileDialog, code: u32, uris: &'static [&'static str]) -> Option<Answer> {
        let bus = Bus::start()?;
        let portal = bus.portal(move |bus, call| {
            let path = documented_path(&call);
            accept(bus, &call, &path);
            respond(bus, &path, code, uris);
        });
        let answer = bus.open(dialog).answer();
        portal.join().expect("the portal");
        Some(answer)
    }

    #[test]
    fn a_chosen_file_is_the_answer_and_every_option_reaches_the_portal() {
        let Some(bus) = Bus::start() else { return };
        let portal = bus.portal(|bus, call| {
            let path = documented_path(&call);
            accept(bus, &call, &path);
            respond(bus, &path, 0, &["file:///tmp/a%20b.png"]);
            call
        });
        let opened = bus.open(FileDialog {
            title: "Pick".into(),
            accept_label: "Use".into(),
            start_folder: Some("/tmp".into()),
            filters: vec![FileFilter {
                name: "Images".into(),
                patterns: vec!["*.png".into()],
                mime_types: vec!["image/*".into()],
            }],
            ..Default::default()
        });
        assert_eq!(opened.answer(), Ok(Some(vec!["/tmp/a b.png".into()])));
        let call = portal.join().expect("the portal");
        assert_eq!(call.member, "OpenFile");
        assert_eq!(call.body[0], Value::String("wayland:abc".into()));
        assert_eq!(call.body[1], Value::String("Pick".into()));
        let text = |s: &str| Value::String(s.into());
        assert_eq!(option_of(&call, "accept_label"), Some(&text("Use")));
        assert_eq!(
            option_of(&call, "current_folder"),
            Some(&Value::Bytes(b"/tmp\0".to_vec()))
        );
        let rules = vec![
            Value::Struct(vec![Value::U32(0), text("*.png")]),
            Value::Struct(vec![Value::U32(1), text("image/*")]),
        ];
        let images = Value::Struct(vec![text("Images"), Value::Array("(us)".into(), rules)]);
        assert_eq!(
            option_of(&call, "filters"),
            Some(&Value::Array("(sa(us))".into(), vec![images]))
        );
        for absent in ["multiple", "directory", "current_name"] {
            assert_eq!(option_of(&call, absent), None, "{absent}");
        }
    }

    #[test]
    fn each_kind_makes_its_call() {
        let yes = Value::Bool(true);
        let name = Value::String("a.txt".into());
        for (kind, member, key, value) in [
            (
                FileDialogKind::OpenFiles,
                "OpenFile",
                "multiple",
                yes.clone(),
            ),
            (FileDialogKind::OpenFolder, "OpenFile", "directory", yes),
            (FileDialogKind::SaveFile, "SaveFile", "current_name", name),
        ] {
            let Some(bus) = Bus::start() else { return };
            let portal = bus.portal(|bus, call| {
                let path = documented_path(&call);
                accept(bus, &call, &path);
                respond(bus, &path, 1, &[]);
                call
            });
            let opened = bus.open(FileDialog {
                kind,
                file_name: "a.txt".into(),
                ..Default::default()
            });
            assert_eq!(opened.answer(), Ok(None));
            let call = portal.join().expect("the portal");
            assert_eq!(call.member, member);
            assert_eq!(option_of(&call, key), Some(&value));
        }
    }

    #[test]
    fn several_files_keep_their_order() {
        let dialog = FileDialog {
            kind: FileDialogKind::OpenFiles,
            ..Default::default()
        };
        let Some(answer) = answer_to(dialog, 0, &["file:///b", "file:///a", "file:///c"]) else {
            return;
        };
        let paths = ["/b", "/a", "/c"].map(PathBuf::from).to_vec();
        assert_eq!(answer, Ok(Some(paths)));
    }

    #[test]
    fn cancelling_is_no_error_and_ending_otherwise_is() {
        if let Some(answer) = answer_to(FileDialog::default(), 1, &[]) {
            assert_eq!(answer, Ok(None));
        }
        if let Some(answer) = answer_to(FileDialog::default(), 2, &[]) {
            assert!(matches!(answer, Err(DialogError::Failed { .. })));
        }
    }

    #[test]
    fn an_answer_without_usable_files_is_an_error() {
        for uris in [&[][..], &["https://example.org/a"]] {
            if let Some(answer) = answer_to(FileDialog::default(), 0, uris) {
                assert!(matches!(answer, Err(DialogError::Failed { .. })));
            }
        }
    }

    #[test]
    fn a_response_before_the_reply_is_not_lost() {
        let Some(bus) = Bus::start() else { return };
        let portal = bus.portal(|bus, call| {
            let path = documented_path(&call);
            respond(bus, &path, 0, &["file:///early"]);
            accept(bus, &call, &path);
        });
        let answer = bus.open(FileDialog::default()).answer();
        assert_eq!(answer, Ok(Some(vec!["/early".into()])));
        portal.join().expect("the portal");
    }

    /// The portal repeats itself, as it can't know when the client listens to the new path.
    #[test]
    fn a_portal_may_return_another_request_path() {
        let Some(bus) = Bus::start() else { return };
        let done = Arc::new(AtomicBool::new(false));
        let stop = done.clone();
        let portal = bus.portal(move |bus, call| {
            accept(bus, &call, "/org/freedesktop/portal/desktop/request/7");
            let unused = documented_path(&call);
            while !stop.load(Ordering::Acquire) {
                respond(bus, &unused, 0, &["file:///wrong"]);
                let path = "/org/freedesktop/portal/desktop/request/7";
                respond(bus, path, 0, &["file:///right"]);
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let answer = bus.open(FileDialog::default()).answer();
        done.store(true, Ordering::Release);
        assert_eq!(answer, Ok(Some(vec!["/right".into()])));
        portal.join().expect("the portal");
    }

    #[test]
    fn the_user_may_take_longer_than_a_call() {
        let Some(bus) = Bus::start() else { return };
        let portal = bus.portal(|bus, call| {
            let path = documented_path(&call);
            accept(bus, &call, &path);
            std::thread::sleep(Duration::from_millis(1500));
            respond(bus, &path, 0, &["file:///late"]);
        });
        let address = bus.address.clone();
        let connect = move || {
            let mut bus = Connection::connect(&address)?;
            bus.call_timeout = Duration::from_millis(1000);
            Ok(bus)
        };
        let answer = open(connect, FileDialog::default()).answer();
        assert_eq!(answer, Ok(Some(vec!["/late".into()])));
        portal.join().expect("the portal");
    }

    #[test]
    fn without_a_portal_or_a_bus_no_dialog_is_available() {
        let answer = open(|| Err(g1_dbus::Error::Address), FileDialog::default()).answer();
        assert!(matches!(answer, Err(DialogError::Unavailable { .. })));
        let Some(bus) = Bus::start() else { return };
        let answer = bus.open(FileDialog::default()).answer();
        assert!(matches!(answer, Err(DialogError::Unavailable { .. })));
    }

    #[test]
    fn a_portal_that_stops_ends_the_dialog() {
        let Some(bus) = Bus::start() else { return };
        let portal = bus.portal(|bus, call| {
            let path = documented_path(&call);
            accept(bus, &call, &path);
        });
        let answer = bus.open(FileDialog::default()).answer();
        assert!(matches!(answer, Err(DialogError::Failed { .. })));
        portal.join().expect("the portal");
    }

    #[test]
    fn dropping_the_handle_closes_the_request() {
        let Some(bus) = Bus::start() else { return };
        let (opened, on_open) = channel();
        let portal = bus.portal(move |bus, call| {
            let path = documented_path(&call);
            accept(bus, &call, &path);
            opened.send(()).expect("the test waits");
            let close = next_call(bus);
            bus.reply(&close, &[]).expect("reply");
            assert_eq!(close.sender, call.sender);
            assert_eq!(close.path, path);
            assert_eq!((&*close.interface, &*close.member), (REQUEST, "Close"));
        });
        let dialog = bus.open(FileDialog::default());
        on_open.recv_timeout(WAIT).expect("the dialog opens");
        drop(dialog);
        portal.join().expect("the portal");
    }

    #[test]
    fn a_handle_dropped_while_the_dialog_opens_closes_it_too() {
        let Some(bus) = Bus::start() else { return };
        let (called, on_call) = channel();
        let (go, dropped) = channel::<()>();
        let portal = bus.portal(move |bus, call| {
            called.send(()).expect("the test waits");
            dropped.recv_timeout(WAIT).expect("the handle is dropped");
            let path = documented_path(&call);
            accept(bus, &call, &path);
            let close = next_call(bus);
            assert_eq!((close.path, &*close.member), (path, "Close"));
        });
        let dialog = bus.open(FileDialog::default());
        on_call.recv_timeout(WAIT).expect("the call arrives");
        drop(dialog);
        go.send(()).expect("the portal waits");
        portal.join().expect("the portal");
    }

    #[test]
    fn uris_decode_to_the_bytes_of_the_path() {
        let path = |bytes: &[u8]| Some(PathBuf::from(OsString::from_vec(bytes.to_vec())));
        assert_eq!(path_of("file:///a%20b/c+d"), path(b"/a b/c+d"));
        assert_eq!(path_of("file://localhost/a"), path(b"/a"));
        assert_eq!(path_of("file:///%C3%A9t%c3%a9"), path("/été".as_bytes()));
        assert_eq!(path_of("file:///été"), path("/été".as_bytes()));
        assert_eq!(path_of("file:///%FF%fe.txt"), path(b"/\xff\xfe.txt"));
        assert_eq!(path_of("file:///100%25"), path(b"/100%"));
        for wrong in [
            "/a",
            "http://a/b",
            "file://",
            "file://elsewhere/a",
            "file:///%",
            "file:///%4",
            "file:///%zz",
            "file:///%+1",
            "file:///a%00b",
        ] {
            assert_eq!(path_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn folders_go_to_the_portal_byte_for_byte() {
        let name = std::ffi::OsStr::from_bytes(b"/a \xff");
        assert_eq!(folder_bytes(Path::new(name)), b"/a \xff\0");
    }
}

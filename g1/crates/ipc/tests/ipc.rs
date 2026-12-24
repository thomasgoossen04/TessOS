//! End-to-end tests through the public API: derived messages, a listener on a real path, descriptor
//! passing and handing a connection over a connection.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

use g1_ipc::{Call, Conn, Error, Fd, Listener, MAX_MESSAGE_BYTES, Message, pair};

#[derive(Debug, Clone, PartialEq, Message)]
#[ipc(crate = g1_ipc)]
struct Spawn {
    program: String,
    args: Vec<String>,
    env: Option<Vec<(String, String)>>,
    priority: i8,
}

#[derive(Debug, Clone, PartialEq, Message)]
#[ipc(crate = g1_ipc)]
struct Pid(u32);

#[derive(Debug, Clone, PartialEq, Message)]
#[ipc(crate = g1_ipc)]
struct Ping;

#[derive(Debug, Clone, PartialEq, Message)]
#[ipc(crate = g1_ipc)]
enum Request {
    Ping,
    Spawn(Spawn),
    Kill { pid: Pid, signal: u8 },
    Nested(Box<Request>),
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("g1-ipc-{}-{name}", std::process::id()))
}

fn connected() -> (Conn, Conn) {
    let (a, b) = pair().expect("pair");
    (Conn::from_fd(a).expect("a"), Conn::from_fd(b).expect("b"))
}

#[test]
fn derived_messages_round_trip() {
    let requests = [
        Request::Ping,
        Request::Spawn(Spawn {
            program: "shell".into(),
            args: vec!["-l".into()],
            env: Some(vec![("HOME".into(), "/home/tia".into())]),
            priority: -3,
        }),
        Request::Kill {
            pid: Pid(42),
            signal: 9,
        },
        Request::Nested(Box::new(Request::Ping)),
    ];
    for request in requests {
        assert_eq!(
            Request::from_bytes(&request.to_bytes()).expect("decodes"),
            request
        );
    }
    assert_eq!(Ping::from_bytes(&Ping.to_bytes()).expect("decodes"), Ping);
}

#[test]
fn unknown_variant_is_a_decode_error() {
    assert!(matches!(
        Request::from_bytes(&[200]),
        Err(Error::Decode { .. })
    ));
}

#[test]
fn listener_serves_clients_and_reports_their_pid() {
    let path = temp_path("listener");
    let listener = Listener::bind(&path).expect("bind");
    let server = std::thread::spawn(move || {
        let conn = listener.accept().expect("accept");
        let call = conn.next_call().expect("a call");
        let request: Request = call.recv().expect("recv").expect("a request");
        assert_eq!(request, Request::Ping);
        call.reply(&Pid(conn.peer().pid)).expect("reply");
    });
    let client = Conn::connect(&path).expect("connect");
    let pid: Pid = client.request(&Request::Ping).expect("request");
    assert_eq!(pid, Pid(std::process::id()));
    assert_eq!(client.peer().pid, std::process::id());
    server.join().expect("server thread");
}

#[test]
fn dropping_the_listener_removes_its_socket_file() {
    let path = temp_path("cleanup");
    let listener = Listener::bind(&path).expect("bind");
    drop(listener);
    assert!(Conn::connect(&path).is_err());
    let again = Listener::bind(&path).expect("bind again");
    drop(again);
}

#[test]
fn second_listener_on_a_live_path_is_refused() {
    let path = temp_path("in-use");
    let _first = Listener::bind(&path).expect("bind");
    assert!(Listener::bind(&path).is_err());
}

#[test]
fn descriptors_arrive_open_and_in_order() {
    let (client, server) = connected();
    let call = client.open();
    for i in 0..20u8 {
        let mut file = tempfile(&format!("fd-{i}"));
        file.write_all(&[i; 3]).expect("write");
        let fds = vec![Fd::from(file.try_clone().expect("clone")), Fd::from(file)];
        call.send_with_fds(&i, fds).expect("send");
    }
    call.finish().expect("finish");

    let incoming = server.next_call().expect("a call");
    let mut seen = 0u8;
    while let Some((i, fds)) = incoming.recv_with_fds::<u8>().expect("recv") {
        assert_eq!(i, seen);
        assert_eq!(fds.len(), 2);
        for fd in fds {
            let mut file = File::from(fd);
            file.seek(SeekFrom::Start(0)).expect("seek");
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).expect("read");
            assert_eq!(bytes, [i; 3]);
        }
        seen += 1;
    }
    assert_eq!(seen, 20);
}

#[test]
fn a_connection_can_be_handed_over_a_connection() {
    let (broker, worker) = connected();
    let worker_thread = std::thread::spawn(move || {
        let call = worker.next_call().expect("a call");
        let ((), mut fds) = call
            .recv_with_fds::<()>()
            .expect("recv")
            .expect("a message");
        call.reply(&()).expect("reply");
        let direct = Conn::from_fd(fds.pop().expect("one fd")).expect("direct conn");
        serve_echo::<String>(&direct);
    });

    let (mine, theirs) = pair().expect("pair");
    let handoff = broker.open();
    handoff.send_with_fds(&(), vec![theirs]).expect("send");
    handoff.finish().expect("finish");
    assert_eq!(handoff.recv::<()>().expect("ack"), Some(()));

    let direct = Conn::from_fd(mine).expect("direct conn");
    let echoed: String = direct
        .request(&"over the handed fd".to_string())
        .expect("request");
    assert_eq!(echoed, "over the handed fd");
    direct.close();
    worker_thread.join().expect("worker thread");
}

#[test]
fn a_sent_descriptor_closes_with_the_receivers_copy() {
    let (sender, receiver) = connected();
    let (mine, theirs) = pair().expect("pair");
    let direct = Conn::from_fd(mine).expect("direct conn");
    let call = sender.open();
    call.send_with_fds(&(), vec![theirs]).expect("send");

    let incoming = receiver.next_call().expect("a call");
    let ((), fds) = incoming
        .recv_with_fds::<()>()
        .expect("recv")
        .expect("a message");
    drop(fds);
    assert!(direct.next_call().is_none());
}

#[test]
fn descriptors_and_large_messages_cross_both_ways() {
    let (a, b) = connected();
    std::thread::scope(|scope| {
        for conn in [&a, &b] {
            scope.spawn(move || {
                let call = conn.open();
                for _ in 0..100 {
                    let fd =
                        Fd::from(File::open(std::env::current_exe().expect("exe")).expect("open"));
                    call.send_with_fds(&vec![0u8; 200_000], vec![fd])
                        .expect("send");
                }
                call.finish().expect("finish");
                assert_eq!(call.recv::<()>().expect("ack"), Some(()));
            });
            scope.spawn(move || {
                let call = conn.next_call().expect("a call");
                let mut seen = 0;
                while let Some((_, fds)) = call.recv_with_fds::<Vec<u8>>().expect("recv") {
                    seen += fds.len();
                }
                assert_eq!(seen, 100);
                call.reply(&()).expect("reply");
            });
        }
    });
}

#[test]
fn many_threads_share_one_connection() {
    let (client, server) = connected();
    let server_thread = std::thread::spawn(move || serve_echo::<u32>(&server));
    std::thread::scope(|scope| {
        for t in 0..8u32 {
            let client = client.clone();
            scope.spawn(move || {
                for i in 0..50u32 {
                    let n = t * 1000 + i;
                    assert_eq!(client.request::<_, u32>(&n).expect("request"), n);
                }
            });
        }
    });
    client.close();
    server_thread.join().expect("server thread");
}

#[test]
fn large_messages_go_through_and_oversized_ones_are_refused() {
    let (client, server) = connected();
    let server_thread = std::thread::spawn(move || serve_echo::<Vec<u8>>(&server));
    let big = vec![7u8; MAX_MESSAGE_BYTES - 16];
    let back: Vec<u8> = client.request(&big).expect("request");
    assert_eq!(back, big);
    let too_big = vec![0u8; MAX_MESSAGE_BYTES + 1];
    assert!(matches!(
        client.open().send(&too_big),
        Err(Error::TooLarge { .. })
    ));
    client.close();
    server_thread.join().expect("server thread");
}

#[test]
fn a_cancelled_stream_stops_the_producer() {
    let (client, server) = connected();
    let producer = std::thread::spawn(move || {
        let call = server.next_call().expect("a call");
        let mut sent = 0u64;
        loop {
            match call.send(&sent) {
                Ok(()) => sent += 1,
                Err(Error::Cancelled) => return sent,
                Err(err) => panic!("unexpected error: {err}"),
            }
        }
    });
    let call = client.open();
    call.finish().expect("finish");
    for expected in 0..10u64 {
        assert_eq!(call.recv::<u64>().expect("recv"), Some(expected));
    }
    call.cancel();
    assert!(producer.join().expect("producer") >= 10);
}

#[test]
fn a_relayed_connection_works_both_ways_and_ends_with_either_side() {
    let path = temp_path("relay");
    let listener = Listener::bind(&path).expect("bind");
    let server = std::thread::spawn(move || {
        let conn = listener.accept().expect("accept");
        echo::<Vec<u8>>(&conn.next_call().expect("a call")).expect("echo");
        let asked: String = conn.request(&"who".to_owned()).expect("asks back");
        assert_eq!(asked, "me");
        assert!(conn.next_call().is_none(), "the far end closed");
    });
    let (near, far) = pair().expect("pair");
    let far = std::fs::File::from(far);
    let input = far.try_clone().expect("clone");
    let relay = std::thread::spawn(move || g1_ipc::relay(path, input, far));
    let conn = Conn::from_fd(near).expect("conn");
    let big = vec![3u8; 1 << 20];
    let back: Vec<u8> = conn.request(&big).expect("request");
    assert_eq!(back, big);
    let call = conn.next_call().expect("a call from the server");
    assert_eq!(call.recv::<String>().expect("recv").as_deref(), Some("who"));
    call.reply(&"me".to_owned()).expect("reply");
    drop(call);
    conn.close();
    relay.join().expect("relay thread").expect("relay");
    server.join().expect("server thread");
}

#[test]
fn a_call_counts_as_cancelled_when_the_connection_is_gone() {
    let (client, server) = connected();
    let call = client.open();
    call.send(&1u8).expect("send");
    let incoming = server.next_call().expect("a call");
    assert!(!incoming.is_cancelled());
    client.close();
    assert!(server.next_call().is_none());
    assert!(incoming.is_cancelled());
}

fn serve_echo<M: Message>(conn: &Conn) {
    while let Some(call) = conn.next_call() {
        echo::<M>(&call).expect("echo");
    }
}

fn echo<M: Message>(call: &Call) -> Result<(), Error> {
    let message: M = call.recv()?.ok_or(Error::NoReply)?;
    call.reply(&message)
}

fn tempfile(name: &str) -> File {
    let path = temp_path(name);
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .expect("create temp file");
    std::fs::remove_file(&path).expect("unlink temp file");
    file
}

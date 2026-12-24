//! Streaming client reads: chunked bodies as they arrive, server-sent events and aborting.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use g1_http::{AbortHandle, Client, ClientOptions, Error, Method, Request, SseReader, Status};

fn serve_once(handler: impl FnOnce(TcpStream) + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut line = String::new();
        while reader.read_line(&mut line).expect("read head") > 2 {
            line.clear();
        }
        handler(stream);
    });
    format!("http://{addr}/events")
}

fn write_chunk(stream: &mut TcpStream, data: &str) {
    write!(stream, "{:x}\r\n{data}\r\n", data.len()).expect("chunk");
    stream.flush().expect("flush");
}

#[test]
fn open_returns_before_the_body_is_complete() {
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let url = serve_once(move |mut stream| {
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n")
            .expect("head");
        write_chunk(&mut stream, "data: one\n\n");
        go_rx.recv().expect("wait for the client");
        write_chunk(&mut stream, "data: two\n\n");
        stream.write_all(b"0\r\n\r\n").expect("end");
    });
    let resp = Client::default()
        .open(
            &url,
            Request::new(Method::Get, "/"),
            &AbortHandle::default(),
        )
        .expect("open");
    assert_eq!(resp.status, Status::OK);
    let mut events = SseReader::new(resp);
    assert_eq!(events.next_event().expect("one").expect("some").data, "one");
    go_tx.send(()).expect("release the server");
    assert_eq!(events.next_event().expect("two").expect("some").data, "two");
    assert!(events.next_event().expect("end").is_none());
}

#[test]
fn abort_unblocks_a_waiting_read() {
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let url = serve_once(move |mut stream| {
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n")
            .expect("head");
        let _ = done_rx.recv_timeout(Duration::from_secs(10));
    });
    let abort = AbortHandle::default();
    let mut resp = Client::default()
        .open(&url, Request::new(Method::Get, "/"), &abort)
        .expect("open");
    let started = Instant::now();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        abort.abort();
    });
    let mut buf = [0u8; 16];
    let err = resp.read(&mut buf).expect_err("aborted");
    assert_eq!(err.kind(), std::io::ErrorKind::ConnectionAborted);
    assert!(started.elapsed() < Duration::from_secs(5));
    let _ = done_tx.send(());
}

#[test]
fn read_timeout_bounds_the_gap_between_pieces() {
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let url = serve_once(move |mut stream| {
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n")
            .expect("head");
        let _ = done_rx.recv_timeout(Duration::from_secs(10));
    });
    let client = Client::new(ClientOptions {
        read_timeout: Some(Duration::from_millis(100)),
        ..Default::default()
    });
    let mut resp = client
        .open(
            &url,
            Request::new(Method::Get, "/"),
            &AbortHandle::default(),
        )
        .expect("open");
    let mut buf = [0u8; 16];
    let err = resp.read(&mut buf).expect_err("timed out");
    assert!(matches!(
        err.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ));
    let _ = done_tx.send(());
}

#[test]
fn abort_while_waiting_for_headers_returns_aborted() {
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let url = serve_once(move |_stream| {
        let _ = done_rx.recv_timeout(Duration::from_secs(10));
    });
    let abort = AbortHandle::default();
    let remote = abort.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        remote.abort();
    });
    let started = Instant::now();
    let result = Client::default().open(&url, Request::new(Method::Get, "/"), &abort);
    assert!(matches!(result, Err(Error::Aborted)));
    assert!(started.elapsed() < Duration::from_secs(5));
    let _ = done_tx.send(());
}

#[test]
fn aborted_handle_fails_before_connecting() {
    let abort = AbortHandle::default();
    abort.abort();
    let result = Client::default().open(
        "http://127.0.0.1:9/never",
        Request::new(Method::Get, "/"),
        &abort,
    );
    assert!(matches!(result, Err(Error::Aborted)));
}

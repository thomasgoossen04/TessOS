//! A tiny kernel and shell in two processes: requests, a cancelled event stream, the peer's
//! credentials and a file handed over the connection.

#![allow(clippy::print_stdout)]

use std::io::{Read, Seek, Write};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use g1::ipc::{Call, Conn, Error, Fd, Listener, Message};

#[derive(Debug, Message)]
enum Request {
    Hello { name: String },
    Subscribe,
    OpenLog,
}

#[derive(Debug, Message)]
enum Reply {
    Welcome {
        kernel_pid: u32,
        your_uid: Option<u32>,
    },
    Tick(u64),
    Log,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, path] = args.as_slice()
        && flag == "--shell"
    {
        return shell(Path::new(path));
    }
    let path = std::env::temp_dir().join(format!("g1-ipc-example-{}", std::process::id()));
    kernel(&path)
}

fn kernel(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let listener = Listener::bind(path)?;
    let mut shell = Command::new(std::env::current_exe()?)
        .arg("--shell")
        .arg(path)
        .spawn()?;
    let conn = listener.accept()?;
    let peer = conn.peer().clone();
    println!(
        "kernel: shell connected (pid {}, uid {:?}, sid {:?})",
        peer.pid, peer.uid, peer.sid
    );
    assert_eq!(peer.pid, shell.id(), "the OS reports the shell's own pid");

    while let Some(call) = conn.next_call() {
        match call.recv::<Request>()? {
            Some(Request::Hello { name }) => {
                println!("kernel: hello from {name}");
                let welcome = Reply::Welcome {
                    kernel_pid: std::process::id(),
                    your_uid: peer.uid,
                };
                call.reply(&welcome)?;
            }
            Some(Request::Subscribe) => stream_ticks(&call)?,
            Some(Request::OpenLog) => send_log(&call)?,
            None => {}
        }
    }
    shell.wait()?;
    println!("kernel: shell disconnected");
    Ok(())
}

fn stream_ticks(call: &Call) -> Result<(), Error> {
    for tick in 0.. {
        match call.send(&Reply::Tick(tick)) {
            Ok(()) => std::thread::sleep(Duration::from_millis(10)),
            Err(Error::Cancelled) => {
                println!("kernel: subscription cancelled after {tick} ticks");
                return Ok(());
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn send_log(call: &Call) -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("g1-ipc-example-log-{}", std::process::id()));
    let mut log = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    log.write_all(b"boot ok\nshell started\n")?;
    call.send_with_fds(&Reply::Log, vec![Fd::from(log)])?;
    call.finish()?;
    Ok(())
}

fn shell(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Conn::connect(path)?;
    println!("shell: connected to kernel pid {}", conn.peer().pid);

    let welcome: Reply = conn.request(&Request::Hello {
        name: "shell".into(),
    })?;
    println!("shell: {welcome:?}");

    let ticks = conn.open();
    ticks.reply(&Request::Subscribe)?;
    for _ in 0..3 {
        if let Some(tick) = ticks.recv::<Reply>()? {
            println!("shell: {tick:?}");
        }
    }
    ticks.cancel();

    let log = conn.open();
    log.reply(&Request::OpenLog)?;
    if let Some((Reply::Log, mut fds)) = log.recv_with_fds::<Reply>()?
        && let Some(fd) = fds.pop()
    {
        let mut file = std::fs::File::from(fd);
        file.rewind()?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        println!("shell: the kernel's log reads {text:?}");
    }
    Ok(())
}

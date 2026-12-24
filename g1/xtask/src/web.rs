//! `cargo xtask web <example>`: builds an example for the browser and serves it on this machine.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub(crate) const WEB_TARGET: &str = "wasm32-unknown-unknown";
const PORT: u16 = 8080;

/// Builds `example` into `target/web/<example>`, ready for any static file server.
pub(crate) fn build(root: &Path, example: &str) -> Option<PathBuf> {
    let package = format!("example-{example}");
    let args = [
        "build",
        "--release",
        "--package",
        &package,
        "--target",
        WEB_TARGET,
    ];
    println!("== cargo {}", args.join(" "));
    let built = Command::new(crate::cargo_bin())
        .args(args)
        .env(
            "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS",
            "-Ctarget-feature=+simd128 -Cstrip=symbols",
        )
        .current_dir(root)
        .status()
        .is_ok_and(|status| status.success());
    if !built {
        eprintln!("error: can't build {package}; it needs `rustup target add {WEB_TARGET}`");
        return None;
    }
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or(root.join("target"), PathBuf::from);
    let program = target
        .join(WEB_TARGET)
        .join("release")
        .join(format!("{package}.wasm"));
    let crates = root.join("crates");
    let ui = crates.join("ui").join("web");
    let files = [
        (program, "app.wasm"),
        (ui.join("index.html"), "index.html"),
        (ui.join("g1.js"), "g1.js"),
        (
            crates.join("gpu").join("web").join("g1-gpu.js"),
            "g1-gpu.js",
        ),
    ];
    let out = target.join("web").join(example);
    let copied = std::fs::create_dir_all(&out).and_then(|()| {
        files
            .iter()
            .try_for_each(|(from, name)| std::fs::copy(from, out.join(name)).map(drop))
    });
    if let Err(e) = copied {
        eprintln!("error: can't write {}: {e}", out.display());
        return None;
    }
    println!("built {}", out.display());
    Some(out)
}

/// Serves the files of `dir` to this machine until the process is stopped.
pub(crate) fn serve(dir: &Path) -> bool {
    let listener = match TcpListener::bind(("127.0.0.1", PORT))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
    {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("error: can't open a port: {e}");
            return false;
        }
    };
    match listener.local_addr() {
        Ok(address) => println!("serving http://{address} (Ctrl+C stops)"),
        Err(e) => eprintln!("error: {e}"),
    }
    for stream in listener.incoming().flatten() {
        let dir = dir.to_path_buf();
        std::thread::spawn(move || {
            let _ = answer(stream, &dir);
        });
    }
    true
}

fn answer(mut stream: TcpStream, dir: &Path) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    while lines.next().transpose()?.is_some_and(|l| !l.is_empty()) {}
    let path = request.split(' ').nth(1).unwrap_or_default();
    let found = match path.split('?').next() {
        Some("/") => Some(("index.html", "text/html")),
        Some("/g1.js") => Some(("g1.js", "text/javascript")),
        Some("/g1-gpu.js") => Some(("g1-gpu.js", "text/javascript")),
        Some("/app.wasm") => Some(("app.wasm", "application/wasm")),
        _ => None,
    };
    let (status, kind, body) = match found {
        Some((name, kind)) => ("200 OK", kind, std::fs::read(dir.join(name))?),
        None => ("404 Not Found", "text/plain", b"not found".to_vec()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}

//! `cargo xtask dev`: builds TessOS packages into `out/repo/` and serves them over HTTP so the
//! persistent QEMU VM (`cargo xtask vm`) updates directly with `sudo pacman -Syu` without
//! rebuilding the ISO.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};

use crate::signing::{DEV_KEYRING, Key};

const DEFAULT_PORT: u16 = 8090;
const USAGE: &str =
    "usage: cargo xtask dev [--pkg <name>...] [--clean] [--port <port>] [--no-build]";

pub(crate) fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let mut port = DEFAULT_PORT;
    let mut pkgs = Vec::new();
    let mut clean = false;
    let mut no_build = false;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--pkg" => {
                let name = args.get(i + 1).ok_or(USAGE)?;
                pkgs.push((*name).to_owned());
                i += 2;
            }
            "--clean" => {
                clean = true;
                i += 1;
            }
            "--port" => {
                let raw = args.get(i + 1).ok_or(USAGE)?;
                port = raw.parse().map_err(|_| format!("invalid port `{raw}`"))?;
                i += 2;
            }
            "--no-build" => {
                no_build = true;
                i += 1;
            }
            _ => return Err(USAGE.into()),
        }
    }

    if !no_build {
        if !pkgs.is_empty() {
            crate::repo::build_only(root, &pkgs)?;
        } else if clean {
            crate::repo::build_clean(root)?;
        } else {
            crate::repo::build(root)?;
        }
    }

    let repo_dir = root.join("out").join("repo");
    if !repo_dir.is_dir() {
        return Err(format!(
            "{} does not exist; run without --no-build first",
            repo_dir.display()
        ));
    }

    let key = Key::development(root)?;
    serve(&repo_dir, port, key.fingerprint())
}

fn serve(repo_dir: &Path, port: u16, key: &str) -> Result<(), String> {
    let listener = TcpListener::bind(("0.0.0.0", port))
        .map_err(|e| format!("can't listen on port {port}: {e}"))?;
    println!("serving {} on http://0.0.0.0:{port}", repo_dir.display());
    println!("In the VM (one-time setup):");
    println!("  sudo sed -i '/^\\[tessos\\]$/a Server = http://10.0.2.2:{port}' /etc/pacman.conf");
    println!("If it was installed from the ISO of another checkout, also trust this one's key:");
    println!("  curl -O http://10.0.2.2:{port}/{DEV_KEYRING}");
    println!("  sudo pacman-key --add {DEV_KEYRING} && sudo pacman-key --lsign-key {key}");
    println!("Then update anytime with:");
    println!("  sudo pacman -Syu");
    println!("Press Ctrl+C to stop.");

    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        let dir = repo_dir.to_path_buf();
        std::thread::spawn(move || {
            let _ = handle(stream, &dir);
        });
    }
    Ok(())
}

fn resolve_file(repo_dir: &Path, raw_path: &str) -> Option<PathBuf> {
    let path_only = raw_path.split('?').next().unwrap_or(raw_path);
    let trimmed = path_only.trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let rel = Path::new(trimmed);
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let full = repo_dir.join(rel);
    full.is_file().then_some(full)
}

fn handle(mut stream: TcpStream, repo_dir: &Path) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    // Drain request headers.
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        write!(
            stream,
            "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(());
    }

    let Some(file_path) = resolve_file(repo_dir, target) else {
        write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(());
    };

    let mut file = File::open(&file_path)?;
    let len = file.metadata()?.len();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
    )?;
    if method == "GET" {
        std::io::copy(&mut file, &mut stream)?;
    }
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_only_normal_files_inside_repo() {
        let dir = std::env::temp_dir().join(format!("xtask-dev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join("tessos.db"), b"db").expect("write");

        assert!(resolve_file(&dir, "/tessos.db").is_some());
        assert!(resolve_file(&dir, "/tessos.db?v=1").is_some());
        assert!(resolve_file(&dir, "/../etc/passwd").is_none());
        assert!(resolve_file(&dir, "/").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

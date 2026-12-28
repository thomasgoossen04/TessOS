//! The small model behind searching by meaning: where it is, getting it, and running it with
//! llama.cpp on the processor, kept in memory and off the graphics card.

use g1::uic::tr;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use g1::llm::{Client, Error, Options};

use crate::paths;

/// IBM's Granite embedding model: 107 million parameters, 12 languages, Apache 2.0. The commit in
/// the address and the checksum keep it the file that was tried.
const URL: &str = "https://huggingface.co/bartowski/granite-embedding-107m-multilingual-GGUF/resolve/52fed1c818636b7cb8c4e4e3ae73189efeb78081/granite-embedding-107m-multilingual-Q8_0.gguf";
const SHA256: &str = "15691dfe830257f569a1e3521977351d16eac18e48e414908dc98ed9b8455e07";
pub(crate) const SIZE: u64 = 121_020_096;
const NAME: &str = "granite-embedding-107m-multilingual";
const FILE: &str = "granite-embedding-107m-multilingual-Q8_0.gguf";
/// Tokens the model reads of one text.
const CONTEXT: &str = "512";

/// The store of `tess-models` where there is one, and otherwise the owner's own data.
fn folders() -> [PathBuf; 2] {
    [
        Path::new("/var/lib/tessos/models").join(NAME),
        paths::data().join("tessos/models").join(NAME),
    ]
}

/// The downloaded model.
pub(crate) fn model() -> Option<PathBuf> {
    folders()
        .into_iter()
        .map(|dir| dir.join(FILE))
        .find(|file| file.metadata().is_ok_and(|m| m.len() == SIZE))
}

/// Whether llama.cpp, which runs the model, is installed.
pub(crate) fn installed() -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| dir.join("llama-server").is_file())
    })
}

/// Downloads the model, going on where an earlier try stopped, and checks it.
pub(crate) fn download(done: &AtomicU64, stop: &AtomicBool) -> Result<PathBuf, String> {
    if let Some(file) = model() {
        return Ok(file);
    }
    let dir = folders()
        .into_iter()
        .find(|dir| fs::create_dir_all(dir).is_ok())
        .ok_or_else(|| tr!("There is no folder for the model."))?;
    let part = dir.join(format!(".{FILE}.partial"));
    // A partial file of the full size is whole or wrong, and curl can't go on after it.
    if part.metadata().is_ok_and(|m| m.len() >= SIZE) {
        fs::remove_file(&part).map_err(|e| e.to_string())?;
    }
    let mut curl = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--retry", "3", "-C", "-"])
        .args(["--connect-timeout", "20", "--speed-time", "60"])
        .args(["--speed-limit", "1000", "-o"])
        .arg(&part)
        .arg(URL)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| tr!("curl can't run: {error}", error = e))?;
    let status = loop {
        done.store(part.metadata().map_or(0, |m| m.len()), Ordering::Relaxed);
        if stop.load(Ordering::Relaxed) {
            let _ = curl.kill();
            let _ = curl.wait();
            return Err(tr!("Stopped."));
        }
        if let Some(status) = curl.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if !status.success() {
        return Err(tr!(
            "The model could not be downloaded. Check the internet connection."
        ));
    }
    if checksum(&part)? != SHA256 {
        let _ = fs::remove_file(&part);
        return Err(tr!("The download was damaged. Try again."));
    }
    let file = dir.join(FILE);
    fs::rename(&part, &file).map_err(|e| e.to_string())?;
    Ok(file)
}

fn checksum(file: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum")
        .arg("--")
        .arg(file)
        .output()
        .map_err(|e| tr!("sha256sum can't run: {error}", error = e))?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .trim_start_matches('\\')
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_owned())
}

/// Deletes the model.
pub(crate) fn remove() -> Result<(), String> {
    for dir in folders() {
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The running model.
pub(crate) struct Engine {
    server: Child,
    client: Client,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn args(model: &Path, port: u16) -> Vec<String> {
    let model = model.to_string_lossy();
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 4).clamp(1, 4));
    [
        // The model goes when this program does, however it ends.
        "--pdeathsig",
        "TERM",
        "llama-server",
        "--model",
        &model,
        "--embedding",
        "--device",
        "none",
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--threads",
        &threads.to_string(),
        // One text at a time needs the least memory.
        "--parallel",
        "1",
        "--ctx-size",
        CONTEXT,
        "--batch-size",
        CONTEXT,
        "--ubatch-size",
        CONTEXT,
    ]
    .map(str::to_owned)
    .into()
}

impl Engine {
    pub(crate) fn start(model: &Path) -> Result<Engine, String> {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| tr!("no port is free: {error}", error = e))?
            .port();
        let server = Command::new("setpriv")
            .args(args(model, port))
            .env("CUDA_VISIBLE_DEVICES", "")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| tr!("llama-server can't run: {error}", error = e))?;
        let mut engine = Engine {
            server,
            client: Client::new(Options {
                base_url: format!("http://127.0.0.1:{port}/v1"),
                embedding_model: NAME.into(),
                timeout: Some(Duration::from_secs(60)),
                ..Default::default()
            }),
        };
        let start = Instant::now();
        while engine.client.embed(&["ready"]).is_err() {
            if let Ok(Some(status)) = engine.server.try_wait() {
                return Err(tr!("llama-server ended ({status}).", status = status));
            }
            if start.elapsed() > Duration::from_secs(60) {
                return Err(tr!("The model doesn't answer."));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(engine)
    }

    pub(crate) fn embedder(&self) -> Embedder {
        Embedder(self.client.clone())
    }
}

/// Turns texts into vectors, from any thread.
#[derive(Clone)]
pub(crate) struct Embedder(pub(crate) Client);

impl Embedder {
    pub(crate) fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let parts: Vec<&str> = texts.iter().map(String::as_str).collect();
        match self.0.embed(&parts) {
            Ok(got) if got.vectors.len() == texts.len() => Ok(got.vectors),
            Ok(_) => Err(tr!("The model skipped a text.")),
            // One text of the batch has more tokens than the model reads.
            Err(Error::Api { .. }) if texts.len() > 1 => {
                let one = |t: &String| self.embed(std::slice::from_ref(t));
                texts.iter().map(|t| Ok(one(t)?.remove(0))).collect()
            }
            Err(Error::Api { .. }) if texts.iter().any(|t| t.chars().count() > 40) => {
                let half = |t: &String| t.chars().take(t.chars().count() / 2).collect();
                self.embed(&texts.iter().map(half).collect::<Vec<_>>())
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{FakeReply, FakeServer};

    #[test]
    fn the_model_stays_off_the_graphics_card() {
        let args = args(Path::new("/m.gguf"), 1234).join(" ");
        assert!(args.contains("llama-server --model /m.gguf --embedding --device none "));
        assert!(args.contains("--host 127.0.0.1 --port 1234 "));
        assert!(URL.ends_with(FILE));
    }

    #[test]
    fn a_text_too_long_is_shortened() {
        let too_long = || FakeReply::error(500, "input is too large to process");
        let server = FakeServer::start(vec![
            too_long(),
            FakeReply::Embeddings(vec![vec![1.0, 0.0]]),
            too_long(),
            FakeReply::Embeddings(vec![vec![0.0, 1.0]]),
        ])
        .expect("server");
        let embedder = Embedder(Client::new(Options {
            embedding_model: "m".into(),
            ..server.options()
        }));
        let texts = ["short".to_owned(), "long ".repeat(20)];
        let got = embedder.embed(&texts).expect("vectors");
        assert_eq!(got, [vec![1.0, 0.0], vec![0.0, 1.0]]);
        assert_eq!(server.requests().len(), 4);
    }
}

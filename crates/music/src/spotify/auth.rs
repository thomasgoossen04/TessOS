//! Signing in with OAuth's PKCE flow, which needs no secret. The refresh token is in the owner's
//! keyring, and the access token of an hour in the runtime folder, which is in memory and only the
//! owner's.

use super::Error;
use super::http::{self, Request, encode};
use g1::fs::FileLock;
use g1::llm::JsonValue;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TOKENS: &str = "https://accounts.spotify.com/api/token";
/// What the owner registers with their app, where Spotify sends the browser back to.
pub const REDIRECT: &str = "http://127.0.0.1:8898/callback";
const ADDRESS: &str = "127.0.0.1:8898";
const SCOPES: &str = "user-read-playback-state user-modify-playback-state playlist-read-private \
     playlist-read-collaborative user-library-read user-library-modify";
/// How long the owner has to sign in.
const PATIENCE: Duration = Duration::from_secs(300);

fn base64url(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .fold(0u32, |n, byte| (n << 8) | u32::from(*byte))
            << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(char::from(LETTERS[(n >> (18 - 6 * i)) as usize & 63]));
        }
    }
    out
}

fn random() -> Result<String, String> {
    let mut bytes = [0; 48];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|e| format!("no random numbers: {e}"))?;
    Ok(base64url(&bytes))
}

/// Runs a program with `input` and returns what it prints.
fn pipe(program: &str, arguments: &[&str], input: &str) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        drop(stdin.write_all(input.as_bytes()));
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("{program} failed: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        Err(format!("{program} failed: {}", said.trim()))
    }
}

/// The SHA-256 sum of the verifier, as PKCE sends it.
fn challenge(verifier: &str) -> Result<String, String> {
    let sum = pipe("sha256sum", &[], verifier)?;
    let hex = sum.get(..64).ok_or("sha256sum said nothing")?;
    let bytes: Option<Vec<u8>> = (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect();
    Ok(base64url(&bytes.ok_or("sha256sum said nonsense")?))
}

/// The attributes the refresh token has in the keyring.
fn attributes(client: &str) -> [&str; 4] {
    ["service", "tessos-music-spotify", "client", client]
}

fn store(client: &str, refresh: &str) -> Result<(), String> {
    let arguments = [
        &["store", "--label=Spotify (TessOS)"][..],
        &attributes(client),
    ]
    .concat();
    pipe("secret-tool", &arguments, refresh)
        .map(drop)
        .map_err(|e| format!("The keyring didn't take the sign-in. {e}"))
}

fn stored(client: &str) -> Option<String> {
    if client.is_empty() {
        return None;
    }
    let arguments = [&["lookup"][..], &attributes(client)].concat();
    let secret = pipe("secret-tool", &arguments, "").ok()?;
    let secret = secret.trim();
    (!secret.is_empty()).then(|| secret.to_owned())
}

/// Whether the owner has signed in with the app `client`.
pub fn connected(client: &str) -> bool {
    stored(client).is_some()
}

fn runtime(name: &str) -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(dir).join(name))
}

/// Forgets the sign-in on this computer.
pub fn disconnect(client: &str) -> Result<(), String> {
    drop(std::fs::remove_file(runtime("tess-music-spotify")?));
    if stored(client).is_none() {
        return Ok(());
    }
    pipe(
        "secret-tool",
        &[&["clear"][..], &attributes(client)].concat(),
        "",
    )
    .map(drop)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// The access token in the file, unless it ends soon or is of another app.
fn cached(file: &str, client: &str, now: u64) -> Option<String> {
    let mut lines = file.lines();
    let (of, ends, token) = (lines.next()?, lines.next()?, lines.next()?);
    let fresh = ends.parse::<u64>().ok()? > now + 60;
    (of == client && fresh && !token.is_empty()).then(|| token.to_owned())
}

/// Keeps the tokens of a reply and returns the access token.
fn keep(client: &str, reply: &JsonValue) -> Result<String, String> {
    let text = |key: &str| reply.get(key).and_then(JsonValue::as_str);
    let token = text("access_token").ok_or("Spotify sent no token.")?;
    // The one before stops working when there is another.
    if let Some(refresh) = text("refresh_token") {
        store(client, refresh)?;
    }
    let lasts = reply.get("expires_in").and_then(JsonValue::as_u64);
    let file = format!("{client}\n{}\n{token}\n", now() + lasts.unwrap_or(3600));
    let path = runtime("tess-music-spotify")?;
    let write = || {
        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        out.set_permissions(PermissionsExt::from_mode(0o600))?;
        out.write_all(file.as_bytes())
    };
    write().map_err(|e| format!("can't write {}: {e}", path.display()))?;
    Ok(token.to_owned())
}

fn ask(form: &[(&str, &str)]) -> Result<JsonValue, Error> {
    let body: Vec<String> = form
        .iter()
        .map(|(key, value)| format!("{key}={}", encode(value)))
        .collect();
    let reply = http::send(&Request {
        method: "POST",
        url: TOKENS.into(),
        bearer: None,
        body: Some(("application/x-www-form-urlencoded", body.join("&"))),
    })?;
    let json = JsonValue::parse(&reply.body).unwrap_or_default();
    match json.get("error").and_then(JsonValue::as_str) {
        None if reply.status == 200 => Ok(json),
        Some("invalid_grant") => Err(Error::SignedOut),
        Some("invalid_client") => Err(Error::Said("Spotify doesn't know this client ID.".into())),
        _ => Err(Error::Said(format!(
            "Spotify answered with error {} to signing in.",
            reply.status
        ))),
    }
}

/// An access token. `fresh` asks for another one than the last, which Spotify refused.
pub(super) fn token(client: &str, fresh: bool) -> Result<String, Error> {
    let path = runtime("tess-music-spotify")?;
    // A refresh can end the token before it, so only one program does it at a time.
    let _guard = FileLock::exclusive(runtime("tess-music-spotify.lock")?)
        .map_err(|e| Error::Said(e.to_string()))?;
    if !fresh
        && let Some(token) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|file| cached(&file, client, now()))
    {
        return Ok(token);
    }
    let refresh = stored(client).ok_or(Error::SignedOut)?;
    let reply = ask(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", &refresh),
        ("client_id", client),
    ]);
    if reply == Err(Error::SignedOut) {
        drop(disconnect(client));
    }
    Ok(keep(client, &reply?)?)
}

/// The code in the request line of the browser that comes back, `None` for any other request.
fn answer(request: &str, state: &str) -> Option<Result<String, String>> {
    let query = request
        .strip_prefix("GET /callback?")?
        .split_whitespace()
        .next()?;
    let get = |key: &str| {
        query.split('&').find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name == key).then(|| crate::players::percent_decode(value))?
        })
    };
    if get("state").as_deref() != Some(state) {
        return None;
    }
    Some(match get("code") {
        Some(code) => Ok(code),
        None => Err("Spotify was not given access.".into()),
    })
}

fn respond(mut stream: TcpStream, status: &str, said: &str) {
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>TessOS</title>\
         <body style=\"font:18px sans-serif;margin:4em auto;max-width:30em\"><p>{said}</p>"
    );
    drop(write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    ));
}

/// Waits for the browser to come back with the code.
fn wait(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        drop(stream.set_nonblocking(false));
        drop(stream.set_read_timeout(Some(Duration::from_secs(2))));
        let mut buffer = [0; 8192];
        let mut length = 0;
        while !buffer[..length].contains(&b'\n') && length < buffer.len() {
            match stream.read(&mut buffer[length..]) {
                Ok(n) if n > 0 => length += n,
                _ => break,
            }
        }
        match answer(&String::from_utf8_lossy(&buffer[..length]), state) {
            Some(Ok(code)) => {
                respond(
                    stream,
                    "200 OK",
                    "Spotify is connected. You can close this page.",
                );
                return Ok(code);
            }
            Some(Err(said)) => {
                respond(stream, "200 OK", &said);
                return Err(said);
            }
            None => respond(stream, "404 Not Found", "There is nothing here."),
        }
    }
    Err("Nobody signed in within five minutes.".into())
}

/// Signs the owner in with the app `client`. `open` shows them a page in their browser.
pub fn connect(client: &str, open: impl FnOnce(&str)) -> Result<(), String> {
    if !crate::config::is_client_id(client) {
        return Err("A client ID has 32 digits and letters from a to f.".into());
    }
    let listener = TcpListener::bind(ADDRESS)
        .map_err(|e| format!("Another program or sign-in uses {ADDRESS}: {e}"))?;
    let (verifier, state) = (random()?, random()?);
    open(&format!(
        "https://accounts.spotify.com/authorize?client_id={client}&response_type=code\
         &redirect_uri={}&state={state}&scope={}&code_challenge_method=S256&code_challenge={}",
        encode(REDIRECT),
        encode(SCOPES),
        challenge(&verifier)?
    ));
    let code = wait(&listener, &state)?;
    let reply = ask(&[
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", REDIRECT),
        ("client_id", client),
        ("code_verifier", &verifier),
    ])
    .map_err(|e| match e {
        Error::SignedOut => "Spotify didn't accept the sign-in. Try again.".into(),
        Error::Said(said) => said,
    })?;
    if reply.get("refresh_token").is_none() {
        return Err("Spotify sent no lasting sign-in.".into());
    }
    keep(client, &reply).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_that_of_the_standard() {
        // The example of RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").as_deref(),
            Ok("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
        );
        assert_eq!(base64url(b"a"), "YQ");
        assert_eq!(random().expect("random").len(), 64);
    }

    #[test]
    fn only_the_answer_to_our_question_counts() {
        let get = |query: &str| answer(&format!("GET /callback?{query} HTTP/1.1\r\n"), "s");
        assert_eq!(get("code=a%2Fb&state=s"), Some(Ok("a/b".into())));
        assert_eq!(get("code=a&state=other"), None);
        assert_eq!(get("code=a"), None);
        assert!(get("error=access_denied&state=s").is_some_and(|a| a.is_err()));
        assert_eq!(answer("GET /favicon.ico HTTP/1.1", "s"), None);
    }

    #[test]
    fn an_access_token_is_used_until_it_ends() {
        let file = "id\n1000\ntoken\n";
        assert_eq!(cached(file, "id", 500), Some("token".into()));
        assert_eq!(cached(file, "id", 950), None);
        assert_eq!(cached(file, "other", 500), None);
        assert_eq!(cached("", "id", 500), None);
    }
}

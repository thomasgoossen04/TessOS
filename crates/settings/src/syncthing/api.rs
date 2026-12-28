//! Requests to the owner's Syncthing over its REST API, with the address and key from its
//! configuration file.

use g1::uic::tr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use g1::http::{Client, ClientOptions, Method, Request};
use g1::llm::JsonValue;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Error {
    /// Nothing answers: Syncthing isn't running or was never started.
    Down,
    /// What Syncthing said about a request it refused.
    Refused(String),
}

impl Error {
    pub(super) fn text(self) -> String {
        match self {
            Error::Down => tr!("Syncthing isn't running."),
            Error::Refused(said) => said,
        }
    }
}

/// How to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Route {
    Http,
    /// Over TLS or a Unix socket, which `curl` speaks. The arguments that make it do so.
    Curl(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Api {
    pub(super) base: String,
    key: String,
    route: Route,
}

/// Where Syncthing keeps its configuration, the old place first as it does itself.
fn config_file(home: &Path) -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    [
        home.join(".config/syncthing"),
        state
            .unwrap_or_else(|| home.join(".local/state"))
            .join("syncthing"),
    ]
    .into_iter()
    .map(|dir| dir.join("config.xml"))
    .find(|file| file.is_file())
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Percent-encodes `text` for a query.
pub(super) fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl Api {
    pub(super) fn open(home: &Path) -> Result<Api, Error> {
        let file = config_file(home).ok_or(Error::Down)?;
        let text = std::fs::read_to_string(&file).map_err(|e| {
            Error::Refused(tr!("can't read {file}: {e}", file = file.display(), e = e))
        })?;
        Api::parse(&text).ok_or(Error::Refused(tr!(
            "Syncthing's configuration file has no address for its interface."
        )))
    }

    fn parse(config: &str) -> Option<Api> {
        let gui = config.split_once("<gui ")?.1.split_once("</gui>")?.0;
        let (attributes, body) = gui.split_once('>')?;
        let element = |name: &str| {
            let rest = body.split_once(&format!("<{name}>"))?.1;
            Some(unescape(rest.split_once(&format!("</{name}>"))?.0.trim()))
        };
        let address = element("address")?;
        let key = element("apikey")?;
        let tls = attributes.contains("tls=\"true\"");
        let scheme = if tls { "https" } else { "http" };
        let socket = address.strip_prefix("unix://").unwrap_or(&address);
        // The certificate is Syncthing's own, made for this computer.
        let mut curl: Vec<String> = if tls {
            vec!["--insecure".into()]
        } else {
            Vec::new()
        };
        let base = if socket.starts_with('/') {
            curl.extend(["--unix-socket".into(), socket.into()]);
            format!("{scheme}://localhost")
        } else {
            let (host, port) = address.rsplit_once(':')?;
            let host = match host {
                "" | "0.0.0.0" | "[::]" => "127.0.0.1",
                host => host,
            };
            format!("{scheme}://{host}:{port}")
        };
        let route = if curl.is_empty() {
            Route::Http
        } else {
            Route::Curl(curl)
        };
        Some(Api { base, key, route })
    }

    /// Sends a request and returns the body of its answer.
    pub(super) fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&JsonValue>,
    ) -> Result<Vec<u8>, Error> {
        let url = format!("{}{path}", self.base);
        let body = body.map(JsonValue::to_string);
        let (status, answer) = match &self.route {
            Route::Http => {
                let client = Client::new(ClientOptions {
                    connect_timeout: Some(Duration::from_secs(3)),
                    max_body_bytes: 256 * 1024 * 1024,
                    ..Default::default()
                });
                let request = Request::new(method, "/")
                    .header("x-api-key", self.key.as_str())
                    .with_body(body.unwrap_or_default());
                let answer = client.send_request(&url, request);
                let answer = answer.map_err(|e| match e {
                    g1::http::Error::Io { .. } | g1::http::Error::ConnectionClosed => Error::Down,
                    e => Error::Refused(e.to_string()),
                })?;
                (answer.status.0, answer.body)
            }
            Route::Curl(arguments) => self.curl(arguments, method, &url, body.as_deref())?,
        };
        if (200..300).contains(&status) {
            return Ok(answer);
        }
        let said = String::from_utf8_lossy(&answer).trim().to_owned();
        Err(Error::Refused(if said.is_empty() {
            tr!("Syncthing answered with status {status}.", status = status)
        } else {
            said
        }))
    }

    fn curl(
        &self,
        arguments: &[String],
        method: Method,
        url: &str,
        body: Option<&str>,
    ) -> Result<(u16, Vec<u8>), Error> {
        let failed = |e: std::io::Error| Error::Refused(tr!("can't run curl: {e}", e = e));
        let mut child = Command::new("curl")
            .args(["-sS", "--max-time", "30", "-w", "%{http_code}", "-K", "-"])
            .args(arguments)
            .args(["-X", method.as_str(), "--", url])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        // The key and what is sent stay off the command line, where others could read them.
        let quote = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let mut config = format!("header = \"X-API-Key: {}\"\n", quote(&self.key));
        if let Some(body) = body {
            config.push_str(&format!("data-binary = \"{}\"\n", quote(body)));
        }
        if let Some(mut input) = child.stdin.take() {
            drop(input.write_all(config.as_bytes()));
        }
        let out = child.wait_with_output().map_err(failed)?;
        if !out.status.success() || out.stdout.len() < 3 {
            return Err(Error::Down);
        }
        let mut answer = out.stdout;
        let status = answer.split_off(answer.len() - 3);
        let status = String::from_utf8_lossy(&status).parse().unwrap_or(0);
        Ok((status, answer))
    }

    pub(super) fn get(&self, path: &str) -> Result<JsonValue, Error> {
        let answer = self.send(Method::Get, path, None)?;
        JsonValue::parse(&String::from_utf8_lossy(&answer)).map_err(|e| {
            Error::Refused(tr!(
                "Syncthing's answer to {path} is not valid: {e}",
                path = path,
                e = e
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(attributes: &str, address: &str) -> Api {
        Api::parse(&format!(
            "<configuration><device id=\"X\"><address>dynamic</address></device>\n<gui {attributes}>\n\
             <address>{address}</address>\n<apikey>a&amp;b</apikey></gui></configuration>"
        ))
        .expect("an address")
    }

    #[test]
    fn the_interface_is_found_in_the_configuration() {
        let plain = api("enabled=\"true\" tls=\"false\"", "127.0.0.1:8384");
        assert_eq!(plain.base, "http://127.0.0.1:8384");
        assert_eq!((plain.key.as_str(), &plain.route), ("a&b", &Route::Http));
        for everywhere in ["0.0.0.0:8384", ":8384", "[::]:8384"] {
            assert_eq!(api("tls=\"false\"", everywhere).base, plain.base);
        }
        let tls = api("tls=\"true\"", "[::1]:9000");
        assert_eq!(tls.base, "https://[::1]:9000");
        assert_eq!(tls.route, Route::Curl(vec!["--insecure".into()]));
        let socket = api("tls=\"false\"", "/run/user/1000/st.sock");
        assert_eq!(socket.base, "http://localhost");
        assert!(matches!(socket.route, Route::Curl(a) if a[1] == "/run/user/1000/st.sock"));
        assert!(Api::parse("<configuration></configuration>").is_none());
    }

    #[test]
    fn queries_are_encoded() {
        assert_eq!(encode("a b&c/ü"), "a%20b%26c%2F%C3%BC");
    }
}

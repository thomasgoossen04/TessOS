//! Requests to Spotify with `curl`, which gets them on its standard input: a command line can be
//! read by every program.

use std::io::Write;
use std::process::{Command, Stdio};

pub(super) struct Request {
    pub(super) method: &'static str,
    pub(super) url: String,
    pub(super) bearer: Option<String>,
    /// Its type and content.
    pub(super) body: Option<(&'static str, String)>,
}

#[derive(Debug)]
pub(super) struct Reply {
    pub(super) status: u16,
    pub(super) body: String,
}

/// `text` for a part of an address or a form.
pub(super) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A value in a config file of `curl`.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn config(request: &Request) -> String {
    let mut lines = vec![
        format!("url = {}", quote(&request.url)),
        format!("request = {}", quote(request.method)),
    ];
    if let Some(token) = &request.bearer {
        lines.push(format!(
            "header = {}",
            quote(&format!("Authorization: Bearer {token}"))
        ));
    }
    if let Some((kind, content)) = &request.body {
        lines.push(format!(
            "header = {}",
            quote(&format!("Content-Type: {kind}"))
        ));
        lines.push(format!("data-raw = {}", quote(content)));
    } else if request.method != "GET" {
        lines.push(format!("header = {}", quote("Content-Length: 0")));
    }
    lines.join("\n") + "\n"
}

pub(super) fn send(request: &Request) -> Result<Reply, String> {
    let mut child = Command::new("curl")
        .args(["-q", "-sS", "--proto", "=https", "--max-time", "15"])
        .args(["--write-out", "\n%{http_code}", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        drop(stdin.write_all(config(request).as_bytes()));
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("curl failed: {e}"))?;
    if !output.status.success() {
        return Err("Spotify can't be reached. Is there a connection to the internet?".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    Ok(Reply {
        status: status.trim().parse().unwrap_or(0),
        body: body.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_in_a_request_adds_a_line_to_it() {
        let request = Request {
            method: "PUT",
            url: format!("https://a/?q={}", encode("a b\"\nurl")),
            bearer: Some("t\"\noutput = x".into()),
            body: Some(("application/json", "{\"a\":\"\\n\"}".into())),
        };
        assert_eq!(
            config(&request),
            "url = \"https://a/?q=a%20b%22%0Aurl\"\nrequest = \"PUT\"\n\
             header = \"Authorization: Bearer t\\\"\\noutput = x\"\n\
             header = \"Content-Type: application/json\"\n\
             data-raw = \"{\\\"a\\\":\\\"\\\\n\\\"}\"\n"
        );
    }
}

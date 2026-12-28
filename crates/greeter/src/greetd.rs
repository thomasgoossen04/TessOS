//! Logging in through greetd: JSON messages, each behind its length, on the socket it names in
//! `GREETD_SOCK`.

use std::io::{Read, Write};

use g1::app::{DeJson, SerJson};
use g1::uic::tr;

use crate::accounts::Session;

#[derive(SerJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Create {
    #[nserde(rename = "type")]
    kind: String,
    username: String,
}

#[derive(SerJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Answer {
    #[nserde(rename = "type")]
    kind: String,
    response: String,
}

#[derive(SerJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Start {
    #[nserde(rename = "type")]
    kind: String,
    cmd: Vec<String>,
    env: Vec<String>,
}

#[derive(SerJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Cancel {
    #[nserde(rename = "type")]
    kind: String,
}

#[derive(DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Reply {
    #[nserde(rename = "type")]
    kind: String,
    error_type: Option<String>,
    description: Option<String>,
    auth_message_type: Option<String>,
}

fn exchange<S: Read + Write>(socket: &mut S, request: &str) -> Result<Reply, String> {
    let fail = |e: std::io::Error| tr!("can't talk to the login service: {error}", error = e);
    let length = u32::try_from(request.len()).map_err(|e| e.to_string())?;
    socket.write_all(&length.to_ne_bytes()).map_err(fail)?;
    socket.write_all(request.as_bytes()).map_err(fail)?;
    let mut length = [0; 4];
    socket.read_exact(&mut length).map_err(fail)?;
    let length = u32::from_ne_bytes(length).min(1 << 20);
    let mut reply = vec![0; length as usize];
    socket.read_exact(&mut reply).map_err(fail)?;
    let reply = String::from_utf8(reply).map_err(|e| e.to_string())?;
    Reply::deserialize_json(&reply)
        .map_err(|e| tr!("bad answer from the login service: {error}", error = e))
}

/// Logs `user` in and asks for `session` to start once the greeter has exited.
pub(crate) fn log_in<S: Read + Write>(
    socket: &mut S,
    user: &str,
    password: &str,
    session: &Session,
) -> Result<(), String> {
    let create = Create {
        kind: "create_session".into(),
        username: user.into(),
    };
    let mut reply = exchange(socket, &create.serialize_json())?;
    let mut answered = false;
    // greetd asks what PAM asks; only one password is at hand.
    while reply.kind == "auth_message" {
        let asks = matches!(
            reply.auth_message_type.as_deref(),
            Some("secret" | "visible")
        );
        if asks && answered {
            break;
        }
        answered |= asks;
        let answer = Answer {
            kind: "post_auth_message_response".into(),
            response: if asks { password.into() } else { String::new() },
        };
        reply = exchange(socket, &answer.serialize_json())?;
    }
    if reply.kind == "success" {
        let start = Start {
            kind: "start_session".into(),
            cmd: vec![session.command.clone()],
            env: session.environment(),
        };
        reply = exchange(socket, &start.serialize_json())?;
    }
    if reply.kind == "success" {
        return Ok(());
    }
    let why = if reply.error_type.as_deref() == Some("auth_error") {
        tr!("Wrong user name or password.")
    } else {
        reply
            .description
            .unwrap_or_else(|| tr!("The login service asks for more than a password."))
    };
    // The next attempt needs a fresh session.
    let cancel = Cancel {
        kind: "cancel_session".into(),
    };
    let _ = exchange(socket, &cancel.serialize_json());
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A greetd that answers from a list and keeps what it was asked.
    struct Fake {
        replies: std::io::Cursor<Vec<u8>>,
        asked: Vec<u8>,
    }

    impl Fake {
        fn new(replies: &[&str]) -> Fake {
            let mut bytes = Vec::new();
            for reply in replies {
                bytes.extend((reply.len() as u32).to_ne_bytes());
                bytes.extend(reply.as_bytes());
            }
            Fake {
                replies: std::io::Cursor::new(bytes),
                asked: Vec::new(),
            }
        }

        fn asked(&self) -> String {
            String::from_utf8_lossy(&self.asked).into_owned()
        }
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.replies.read(buf)
        }
    }

    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.asked.extend(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    const ASK: &str =
        r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password:"}"#;
    const OK: &str = r#"{"type":"success"}"#;

    fn sway() -> Session {
        Session {
            id: "sway".into(),
            name: "Sway".into(),
            command: "sway".into(),
            desktop: "sway".into(),
        }
    }

    #[test]
    fn answers_with_the_password_and_starts_the_session() {
        let mut greetd = Fake::new(&[ASK, OK, OK]);
        assert_eq!(log_in(&mut greetd, "alex", "a\"b", &sway()), Ok(()));
        let asked = greetd.asked();
        assert!(asked.contains(r#""username":"alex""#), "{asked}");
        assert!(asked.contains(r#""response":"a\"b""#), "{asked}");
        assert!(asked.contains(r#""cmd":["sway"]"#), "{asked}");
    }

    #[test]
    fn a_wrong_password_cancels_the_session() {
        let wrong = r#"{"type":"error","error_type":"auth_error","description":"pam"}"#;
        let mut greetd = Fake::new(&[ASK, wrong, OK]);
        let refused = log_in(&mut greetd, "alex", "x", &sway());
        assert_eq!(refused, Err("Wrong user name or password.".into()));
        assert!(greetd.asked().contains("cancel_session"));
    }
}

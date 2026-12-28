//! Strata settings and owner-reviewed agent loop shared by `tess-agent` and `tess-chat`.

pub mod action;
pub mod session;
pub mod translate;

use g1::llm::{Client, Message, Options, Request};
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

pub const CONFIG: &str = "/etc/tessos/ai.conf";

g1::error! {
    pub enum Error {
        Io { source: io::Error } => "I/O failed: {source}",
        File { source: g1::fs::Error } => "file write failed: {source}",
        Shell { source: g1::proc::Error } => "shell failed: {source}",
        Root => "run tess-agent as the owner, without sudo",
        Model { source: g1::llm::Error } => "model request failed: {source}",
        Input => "supply a model with --model or configure Strata in /etc/tessos/ai.conf, and give a request",
        Settings { reason: &'static str } => "{reason}",
        Declined => "owner declined the action",
        AuthFailed => "sudo authentication failed; check your password",
        Failed { program: String } => "{program} failed",
        Incomplete => "model returned an incomplete answer",
        Limit => "stopped, because the model kept repeating a tool call or reading guides",
        Invalid => "unsupported tool, invalid argument or file outside tool limits",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strata {
    pub server: SocketAddr,
    pub model: String,
}

impl Strata {
    pub fn check(&self) -> Result<(), &'static str> {
        if self.server.port() == 0 || self.server.ip().is_unspecified() {
            return Err("Enter a server IP address and a nonzero port.");
        }
        if self.model.is_empty()
            || self.model.trim() != self.model
            || self.model.chars().any(char::is_control)
        {
            return Err("Enter the model name without surrounding spaces or line breaks.");
        }
        Ok(())
    }

    pub fn file(&self) -> String {
        format!(
            "provider=strata\nserver={}\nmodel={}\n",
            self.server, self.model
        )
    }

    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let mut lines = text.lines();
        let invalid = "invalid Strata settings in ai.conf";
        if lines.next() != Some("provider=strata") {
            return Err(invalid);
        }
        let server = lines
            .next()
            .and_then(|line| line.strip_prefix("server="))
            .and_then(|value| value.parse().ok())
            .ok_or(invalid)?;
        let model = lines
            .next()
            .and_then(|line| line.strip_prefix("model="))
            .ok_or(invalid)?;
        if lines.next().is_some() {
            return Err(invalid);
        }
        let settings = Self {
            server,
            model: model.into(),
        };
        settings.check()?;
        Ok(settings)
    }

    /// Reads saved settings from `/etc/tessos/ai.conf`, returning `Ok(None)` when absent.
    pub fn load_saved() -> Result<Option<Self>, Error> {
        match std::fs::read_to_string(CONFIG) {
            Ok(text) => Self::parse(&text)
                .map(Some)
                .map_err(|reason| Error::Settings { reason }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn client(&self, timeout: Duration) -> Client {
        Client::new(Options {
            base_url: format!("http://{}/v1", self.server),
            model: self.model.clone(),
            timeout: Some(timeout),
            ..Default::default()
        })
    }

    /// The installer sends only a fixed prompt and offers no tools.
    pub fn test_connection(&self) -> Result<(), &'static str> {
        self.check()?;
        let reply = self
            .client(Duration::from_secs(30))
            .chat(&Request {
                messages: vec![Message::user("Reply with just the word OK.")],
                max_tokens: Some(128),
                ..Default::default()
            })
            .map_err(|error| match error {
                g1::llm::Error::Api { .. } => {
                    "The server rejected the request. Check the model name."
                }
                g1::llm::Error::TimedOut => "No answer within 30 seconds. Try again.",
                _ => "Could not reach Strata. Check the address and server.",
            })?;
        if reply.text.trim().is_empty() || !reply.tool_calls.is_empty() {
            return Err("The model gave no text answer. Check the model and retry.");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{FakeReply, FakeServer};

    #[test]
    fn settings_round_trip_and_reject_invalid_fields() {
        let text = "provider=strata\nserver=10.0.2.2:8080\nmodel=Qwen4\n";
        let settings = Strata::parse(text).expect("wizard settings");
        assert_eq!(settings.file(), text);
        for bad in [
            "strata",
            "",
            "provider=openai\n",
            "provider=strata\nserver=127.0.0.1:0\nmodel=test",
            "provider=strata\nserver=127.0.0.1:8080\nmodel=",
        ] {
            assert!(Strata::parse(bad).is_err());
        }
        assert!(Strata::parse(&format!("{text}model=other")).is_err());
    }

    #[test]
    fn checks_a_real_answer_without_tools_or_owner_data() {
        for (reply, success) in [
            (FakeReply::text("OK"), true),
            (FakeReply::error(404, "unknown model"), false),
            (FakeReply::text(""), false),
        ] {
            let server = FakeServer::start(vec![reply]).expect("server");
            let address = server.options().base_url;
            let settings = Strata {
                server: address
                    .trim_start_matches("http://")
                    .trim_end_matches("/v1")
                    .parse()
                    .expect("address"),
                model: "Qwen4".into(),
            };
            assert_eq!(settings.test_connection().is_ok(), success);
            let request = &server.requests()[0];
            assert_eq!(
                request.get("model").and_then(|value| value.as_str()),
                Some("Qwen4")
            );
            assert!(request.get("tools").is_none());
        }
    }
}

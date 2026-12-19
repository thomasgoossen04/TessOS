//! The model can select a package name. TessOS owns the commands and their order.

use super::Error;
use g1::llm::{Client, DeJson, FinishReason, Message, Request, Schema, Tool};

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Install {
    package: String,
}

fn valid_package(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
}

pub(crate) fn ask(
    client: &Client,
    prompt: String,
    mut execute: impl FnMut(&[&str]) -> Result<&'static str, Error>,
) -> Result<String, Error> {
    execute(&[
        "/usr/bin/snapper",
        "-c",
        "root",
        "create",
        "--cleanup-algorithm",
        "number",
        "--description",
        "tess-agent",
    ])?;
    let mut request = Request {
        messages: vec![
            Message::system(
                "You manage TessOS, based on Arch Linux. Use install_package only for packages the owner requested. Report the tool result accurately, including simulations.",
            ),
            Message::user(prompt),
        ],
        tools: vec![Tool::new::<Install>(
            "install_package",
            "Install one Arch repository package by name",
        )],
        ..Default::default()
    };
    let mut remaining = 8;
    loop {
        let reply = client.chat(&request)?;
        match reply.finish_reason {
            FinishReason::Stop if reply.tool_calls.is_empty() && !reply.text.trim().is_empty() => {
                return Ok(reply.text);
            }
            FinishReason::ToolCalls if !reply.tool_calls.is_empty() => {}
            _ => return Err(Error::Incomplete),
        }
        if reply.tool_calls.len() > remaining {
            return Err(Error::Limit);
        }
        remaining -= reply.tool_calls.len();
        request.messages.push(reply.message());
        for call in &reply.tool_calls {
            if call.name != "install_package" {
                return Err(Error::Invalid);
            }
            let Install { package } = call.args()?;
            if !valid_package(&package) {
                return Err(Error::Invalid);
            }
            let result = execute(&["/usr/bin/pacman", "-S", "--needed", "--", &package])?;
            request.messages.push(Message::tool_result(call, result));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{FakeReply, FakeServer, JsonValue};

    fn install() -> FakeReply {
        FakeReply::tool_call("install_package", r#"{"package":"htop"}"#)
    }

    #[test]
    fn one_snapshot_before_chat_and_a_result_for_the_call() {
        let server =
            FakeServer::start(vec![install(), FakeReply::text("Installed.")]).expect("server");
        let mut commands = Vec::new();
        let reply = ask(
            &Client::new(server.options()),
            "install htop".into(),
            |args| {
                assert_eq!(server.requests().len(), commands.len());
                commands.push(args.join(" "));
                Ok("Command succeeded.")
            },
        )
        .expect("session");
        assert_eq!(
            commands,
            [
                "/usr/bin/snapper -c root create --cleanup-algorithm number --description tess-agent",
                "/usr/bin/pacman -S --needed -- htop",
            ]
        );
        assert_eq!(reply, "Installed.");
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        let Some(JsonValue::Array(messages)) = requests[1].get("messages") else {
            panic!("missing messages")
        };
        assert_eq!(
            messages[1].get("content").and_then(JsonValue::as_str),
            Some("install htop")
        );
        assert_eq!(
            messages[2].get("role").and_then(JsonValue::as_str),
            Some("assistant")
        );
        assert_eq!(
            messages[3].get("tool_call_id").and_then(JsonValue::as_str),
            Some("call_1")
        );
        assert_eq!(
            messages[3].get("content").and_then(JsonValue::as_str),
            Some("Command succeeded.")
        );
    }

    #[test]
    fn snapshot_failure_prevents_even_the_first_request() {
        let server = FakeServer::start(vec![install()]).expect("server");
        let result = ask(
            &Client::new(server.options()),
            "install htop".into(),
            |_| {
                Err(Error::Failed {
                    program: "snapper".into(),
                })
            },
        );
        assert!(matches!(result, Err(Error::Failed { .. })));
        assert!(server.requests().is_empty());
    }

    #[test]
    fn refusal_ends_the_session() {
        let server = FakeServer::start(vec![install(), install()]).expect("server");
        let result = ask(
            &Client::new(server.options()),
            "install htop".into(),
            |args| {
                if args[0] == "/usr/bin/snapper" {
                    Ok("snapshot")
                } else {
                    Err(Error::Declined)
                }
            },
        );
        assert!(matches!(result, Err(Error::Declined)));
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn rejects_other_tools_and_non_package_arguments() {
        for name in [
            "", "-U", "--config", "a b", "a;b", "repo/pkg", "../pkg", ".hidden", "a\n", "a\x1b",
        ] {
            assert!(!valid_package(name));
        }
        assert!(valid_package("lib32-gcc-libs"));
        for reply in [
            FakeReply::tool_call("shell", r#"{"package":"htop"}"#),
            FakeReply::tool_call("install_package", r#"{"package":"--help"}"#),
        ] {
            let server = FakeServer::start(vec![reply]).expect("server");
            let result = ask(
                &Client::new(server.options()),
                "install htop".into(),
                |args| {
                    assert_eq!(args[0], "/usr/bin/snapper");
                    Ok("snapshot")
                },
            );
            assert!(matches!(result, Err(Error::Invalid)));
        }
    }

    #[test]
    fn repeated_calls_stop_at_the_limit() {
        let server = FakeServer::start((0..9).map(|_| install()).collect()).expect("server");
        let mut calls = 0;
        let result = ask(
            &Client::new(server.options()),
            "install htop".into(),
            |_| {
                calls += 1;
                Ok("simulated")
            },
        );
        assert!(matches!(result, Err(Error::Limit)));
        assert_eq!(calls, 9);
    }
}

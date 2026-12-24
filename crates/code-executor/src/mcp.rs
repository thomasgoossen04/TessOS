//! The team as tools for an agent, over the Model Context Protocol (JSON-RPC, a
//! message on each line of the standard streams).

use std::io::{BufRead, Write};

use g1::llm::JsonValue;

use crate::protocol::Question;

/// The version that is offered to a client that names none.
const VERSION: &str = "2025-06-18";

type Ask<'a> = &'a dyn Fn(Question) -> Result<String, String>;

/// The tools that only pass on messages and merge, which a program needs no permission for.
pub const FREE: [&str; 5] = [
    "list_agents",
    "send_message",
    "read_messages",
    "merge_agent",
    "list_devices",
];
/// The one that runs commands, for which the program asks as it does for its own.
pub const RUN: &str = "run_on_device";
/// The longest a command may take, and how long it may when the agent doesn't say.
pub const MINUTES: std::ops::RangeInclusive<u64> = 1..=120;
const USUAL_MINUTES: u64 = 15;

/// `optional` inputs come after the others.
fn tool(name: &str, description: &str, inputs: &[(&str, &str)], optional: usize) -> JsonValue {
    let properties = JsonValue::object(inputs.iter().map(|(name, about)| {
        let input =
            JsonValue::object([("type", "string".into()), ("description", (*about).into())]);
        (*name, input)
    }));
    let required = &inputs[..inputs.len() - optional];
    let required = required.iter().map(|(name, _)| (*name).into()).collect();
    JsonValue::object([
        ("name", name.into()),
        ("description", description.into()),
        (
            "inputSchema",
            JsonValue::object([
                ("type", "object".into()),
                ("properties", properties),
                ("required", JsonValue::Array(required)),
            ]),
        ),
    ])
}

/// With `devices`, also the ones for running commands elsewhere.
fn tools(devices: bool) -> JsonValue {
    let mut tools = vec![
        tool(
            "list_agents",
            "The agents working on this project, who the boss is and which one you are.",
            &[],
            0,
        ),
        tool(
            "send_message",
            "Send a message to another agent of this project: a task, a question, an answer or that \
             your work is committed and ready to merge.",
            &[
                ("to", "The agent's name, as list_agents gives it"),
                (
                    "text",
                    "The message, with everything the reader needs to know",
                ),
            ],
            0,
        ),
        tool(
            "read_messages",
            "Read the messages other agents sent you. Each is returned once.",
            &[],
            0,
        ),
        tool(
            "merge_agent",
            "For the boss: merge the committed work of an agent into the project's own folders.",
            &[("agent", "The agent's name")],
            0,
        ),
    ];
    if devices {
        tools.push(tool(
            "list_devices",
            "The owner's other computers this project may use, such as one with Windows or macOS, \
             and what they are.",
            &[],
            0,
        ));
        tools.push(tool(
            RUN,
            "Run a shell command on another computer of the owner, on a copy of your files as they \
             are now, committed or not. Use it to build and test on another system. What git \
             ignores isn't sent and stays there between runs, so builds are incremental. Changes the \
             command makes to files don't come back. Returns the output and the exit code when it \
             ends.",
            &[
                ("device", "Its name, as list_devices gives it"),
                (
                    "command",
                    "For /bin/sh, or cmd on Windows. It runs at the top of the folder",
                ),
                ("folder", "The project's folder to run in; the first one if left out"),
                ("minutes", "How long it may take; 15 if left out"),
            ],
            2,
        ));
    }
    JsonValue::Array(tools)
}

fn call(params: &JsonValue, ask: Ask) -> Result<String, String> {
    let input = |name: &str| {
        params
            .get("arguments")
            .and_then(|arguments| arguments.get(name))
            .and_then(JsonValue::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("`{name}` is missing."))
    };
    ask(match params.get("name").and_then(JsonValue::as_str) {
        Some("list_devices") => Question::Devices,
        Some(RUN) => {
            let minutes = params.get("arguments").and_then(|a| a.get("minutes"));
            let minutes = minutes.and_then(|minutes| {
                let number = minutes.as_f64().map(|minutes| minutes.ceil() as u64);
                number.or_else(|| minutes.as_str()?.trim().parse().ok())
            });
            Question::Run {
                device: input("device")?,
                command: input("command")?,
                folder: input("folder").unwrap_or_default(),
                minutes: minutes.unwrap_or(USUAL_MINUTES),
            }
        }
        Some("list_agents") => Question::Agents,
        Some("read_messages") => Question::Inbox,
        Some("send_message") => Question::Send {
            to: input("to")?,
            text: input("text")?,
        },
        Some("merge_agent") => Question::Merge {
            agent: input("agent")?,
        },
        _ => return Err("There is no such tool.".into()),
    })
}

/// The answer to one message; notifications have none.
fn answer(line: &str, ask: Ask, devices: bool) -> Option<JsonValue> {
    let reply = |id: JsonValue, key: &str, value: JsonValue| {
        JsonValue::object([("jsonrpc", "2.0".into()), ("id", id), (key, value)])
    };
    let error = |code: f64, message: &str| {
        JsonValue::object([("code", code.into()), ("message", message.into())])
    };
    let Ok(message) = JsonValue::parse(line) else {
        return Some(reply(JsonValue::Null, "error", error(-32700.0, "not JSON")));
    };
    let id = message.get("id")?.clone();
    let none = JsonValue::Null;
    let params = message.get("params").unwrap_or(&none);
    let result = match message.get("method").and_then(JsonValue::as_str)? {
        "initialize" => {
            let version = params.get("protocolVersion").and_then(JsonValue::as_str);
            JsonValue::object([
                ("protocolVersion", version.unwrap_or(VERSION).into()),
                (
                    "capabilities",
                    JsonValue::object([("tools", JsonValue::object([]))]),
                ),
                (
                    "serverInfo",
                    JsonValue::object([
                        ("name", "tess-code".into()),
                        ("version", env!("CARGO_PKG_VERSION").into()),
                    ]),
                ),
                (
                    "instructions",
                    ask(Question::Introduce)
                        .unwrap_or_else(|error| error)
                        .into(),
                ),
            ])
        }
        "ping" => JsonValue::object([]),
        "tools/list" => JsonValue::object([("tools", tools(devices))]),
        "tools/call" => {
            let (text, failed) = match call(params, ask) {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            let content = JsonValue::object([("type", "text".into()), ("text", text.into())]);
            JsonValue::object([
                ("content", JsonValue::Array(vec![content])),
                ("isError", failed.into()),
            ])
        }
        _ => return Some(reply(id, "error", error(-32601.0, "no such method"))),
    };
    Some(reply(id, "result", result))
}

/// Answers on the standard streams until they close.
pub fn serve(ask: Ask, devices: bool) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(message) = answer(&line, ask, devices) {
            writeln!(out, "{message}")
                .and_then(|()| out.flush())
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(line: &str) -> Option<JsonValue> {
        let ask = |question| match question {
            Question::Send { to, text } => Ok(format!("{to}: {text}")),
            Question::Run {
                device,
                command,
                folder,
                minutes,
            } => Ok(format!("{device} {command} {folder} {minutes}")),
            Question::Introduce => Ok("You are one.\nWelcome.".into()),
            _ => Err("no".into()),
        };
        answer(line, &ask, true)
    }

    #[test]
    fn a_client_gets_the_introduction_and_the_tools() {
        let hello = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#;
        let reply = talk(hello).expect("reply");
        let result = reply.get("result").expect("result");
        let text = |key: &str| result.get(key).and_then(JsonValue::as_str);
        assert_eq!(text("protocolVersion"), Some("2025-11-25"));
        assert_eq!(text("instructions"), Some("You are one.\nWelcome."));
        assert!(!reply.to_string().contains('\n'), "a message is one line");
        assert!(talk(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let list = talk(r#"{"id":1,"method":"tools/list"}"#).expect("reply");
        let tools = list.get("result").and_then(|r| r.get("tools"));
        assert_eq!(tools.expect("tools").items().len(), FREE.len() + 1);
        let unknown = talk(r#"{"id":2,"method":"server/discover"}"#).expect("reply");
        assert!(unknown.get("error").is_some());
    }

    #[test]
    fn a_call_reaches_the_team_and_its_failure_is_a_result() {
        let call = |params: &str| {
            let line = format!(r#"{{"id":"a","method":"tools/call","params":{params}}}"#);
            let reply = talk(&line).expect("reply");
            let result = reply.get("result").expect("result").clone();
            let text = result.get("content").expect("content").items()[0].clone();
            (
                text.get("text")
                    .and_then(JsonValue::as_str)
                    .map(str::to_owned),
                result.get("isError").and_then(JsonValue::as_bool),
            )
        };
        assert_eq!(
            call(r#"{"name":"send_message","arguments":{"to":"two","text":"hi"}}"#),
            (Some("two: hi".into()), Some(false))
        );
        assert_eq!(call(r#"{"name":"send_message"}"#).1, Some(true));
        for minutes in ["3", "\"3\"", "2.5"] {
            let run = format!(
                r#"{{"name":"run_on_device","arguments":{{"device":"mac","command":"ls","minutes":{minutes}}}}}"#
            );
            assert_eq!(call(&run), (Some("mac ls  3".into()), Some(false)));
        }
        assert_eq!(
            call(r#"{"name":"list_agents"}"#),
            (Some("no".into()), Some(true))
        );
    }
}

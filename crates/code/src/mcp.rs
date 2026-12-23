//! `tess-code mcp`: the team as tools for an agent, over the Model Context Protocol (JSON-RPC, a
//! message on each line of the standard streams).

use std::io::{BufRead, Write};

use g1::llm::JsonValue;

use crate::team::Request;

/// The version that is offered to a client that names none.
const VERSION: &str = "2025-06-18";

type Ask<'a> = &'a dyn Fn(Request) -> Result<String, String>;

fn tool(name: &str, description: &str, inputs: &[(&str, &str)]) -> JsonValue {
    let properties = JsonValue::object(inputs.iter().map(|(name, about)| {
        let input =
            JsonValue::object([("type", "string".into()), ("description", (*about).into())]);
        (*name, input)
    }));
    let required = inputs.iter().map(|(name, _)| (*name).into()).collect();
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

fn tools() -> JsonValue {
    JsonValue::Array(vec![
        tool(
            "list_agents",
            "The agents working on this project, who the boss is and which one you are.",
            &[],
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
        ),
        tool(
            "read_messages",
            "Read the messages other agents sent you. Each is returned once.",
            &[],
        ),
        tool(
            "merge_agent",
            "For the boss: merge the committed work of an agent into the project's own folders.",
            &[("agent", "The agent's name")],
        ),
    ])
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
        Some("list_agents") => Request::Agents,
        Some("read_messages") => Request::Inbox,
        Some("send_message") => Request::Send {
            to: input("to")?,
            text: input("text")?,
        },
        Some("merge_agent") => Request::Merge {
            agent: input("agent")?,
        },
        _ => return Err("There is no such tool.".into()),
    })
}

/// The answer to one message; notifications have none.
fn answer(line: &str, ask: Ask) -> Option<JsonValue> {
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
                    ask(Request::Introduce).unwrap_or_else(|error| error).into(),
                ),
            ])
        }
        "ping" => JsonValue::object([]),
        "tools/list" => JsonValue::object([("tools", tools())]),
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

pub(crate) fn serve(ask: Ask) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(message) = answer(&line, ask) {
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
        answer(line, &|request| match request {
            Request::Send { to, text } => Ok(format!("{to}: {text}")),
            Request::Introduce => Ok("You are one.\nWelcome.".into()),
            _ => Err("no".into()),
        })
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
        assert_eq!(tools.expect("tools").items().len(), 4);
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
        assert_eq!(
            call(r#"{"name":"list_agents"}"#),
            (Some("no".into()), Some(true))
        );
    }
}

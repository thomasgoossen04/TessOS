//! The team as tools for an agent, over the Model Context Protocol (JSON-RPC, a
//! message on each line of the standard streams).

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::{Mutex, MutexGuard, PoisonError};

use g1::ipc::Conn;
use g1::llm::JsonValue;

use crate::protocol::{ModelTask, Question, Still};

/// The version that is offered to a client that names none.
const VERSION: &str = "2025-06-18";

/// Asks a question, and hands over the connection it goes through, which is closed to give up on it.
type Ask<'a> = &'a (dyn Fn(Question, Opened) -> Result<String, String> + Sync);
pub type Opened<'a> = &'a mut dyn FnMut(&Conn);

/// Which tools there are.
#[derive(Debug, Clone, Copy, Default)]
pub struct Offer {
    /// The ones for the other agents.
    pub team: bool,
    /// The ones for running commands elsewhere.
    pub devices: bool,
    /// The ones for showing pages beside the agent.
    pub pages: bool,
    /// The ones for making 3D models.
    pub models: bool,
}

/// The tools that pass on messages, merge, show pages and look at models, which a program needs no permission for.
pub const FREE: [&str; 10] = [
    "list_agents",
    "send_message",
    "read_messages",
    "merge_agent",
    "list_devices",
    "open_page",
    "close_page",
    "model_guide",
    "model_info",
    "model_look",
];
/// The one that runs commands on a device. For it, and for those that run scripts on models or write
/// their files, the program asks as it does for its own.
pub const RUN: &str = "run_on_device";
/// The longest a command may take, and how long it may when the agent doesn't say.
pub const MINUTES: std::ops::RangeInclusive<u64> = 1..=120;
pub const USUAL_MINUTES: u64 = 15;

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

fn tools(offer: Offer) -> JsonValue {
    let mut tools = Vec::new();
    if offer.team {
        tools.extend(team_tools());
    }
    if offer.devices {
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
    if offer.pages {
        tools.push(tool(
            "open_page",
            "Show the owner a file as a page beside you, or bring its page to the front. The page \
             follows the file, so change the file to change the page instead of opening it again. \
             Returns what of it couldn't be loaded.",
            &[(
                "file",
                "Its path: absolute, or relative to your folder for pages or your first folder",
            )],
            0,
        ));
        tools.push(tool(
            "close_page",
            "Close a page beside you once the owner doesn't need it anymore. The file stays.",
            &[("file", "The file it shows; all of your pages if left out")],
            1,
        ));
    }
    if offer.models {
        tools.extend(model_tools());
    }
    JsonValue::Array(tools)
}

fn team_tools() -> [JsonValue; 4] {
    [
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
    ]
}

fn model_tools() -> [JsonValue; 7] {
    const FILE: (&str, &str) = (
        "file",
        "The model: absolute, or relative to your first folder",
    );
    [
        tool(
            "model_guide",
            "How to make 3D models with these tools and work on them with the owner. Read it before \
             you make or change a model.",
            &[],
            0,
        ),
        tool(
            "model_run",
            "Run a Python script in Blender on a 3D model, and show the model to the owner. It starts \
             the model if the file isn't there, and changes nothing if the script fails. Returns what \
             changed, what is wrong with the model, what the owner changed by hand and a picture.",
            &[
                (
                    "file",
                    "The .blend file: absolute, or relative to your first folder",
                ),
                (
                    "script",
                    "The Python code; `bpy` and the helpers in `shapes` are there",
                ),
            ],
            0,
        ),
        tool(
            "model_info",
            "List the parts and materials of a 3D model, and the part the owner clicked.",
            &[FILE],
            0,
        ),
        tool(
            "model_look",
            "Make a picture of a 3D model, or of one part among the others and by itself.",
            &[
                FILE,
                ("part", "The part's name; the whole model if left out"),
                (
                    "from",
                    "front, back, left, right, top, bottom, or corner if left out",
                ),
            ],
            2,
        ),
        tool(
            "model_undo",
            "Take back your last model_run on a model, or your last model_render of a picture.",
            &[("file", "The model or the picture")],
            0,
        ),
        tool(
            "model_render",
            "Make a picture for people: of a 3D model, rendered with light and shadow or drawn by hand in \
             ink, pencil or wash, or of a 2D drawing in an .svg file, which can have views of models \
             with labels and measurements in it, such as a blueprint. It is shown to the owner, who can stop it. \
             A draft takes seconds and a final one can take many minutes.",
            &[&[FILE], &Still::INPUTS[..]].concat(),
            Still::INPUTS.len(),
        ),
        tool(
            "model_export",
            "Export a 3D model for other programs.",
            &[
                FILE,
                ("to", "The .glb, .gltf, .fbx, .obj or .stl file to write"),
            ],
            0,
        ),
    ]
}

/// What a call of a tool asks, from its `name` and its `arguments`.
pub fn question(params: &JsonValue) -> Result<Question, String> {
    let input = |name: &str| {
        params
            .get("arguments")
            .and_then(|arguments| arguments.get(name))
            .and_then(JsonValue::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("`{name}` is missing."))
    };
    Ok(match params.get("name").and_then(JsonValue::as_str) {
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
        Some("open_page") => Question::OpenPage {
            file: input("file")?,
        },
        Some("close_page") => Question::ClosePage {
            file: input("file").unwrap_or_default(),
        },
        Some("model_guide") => Question::Model {
            file: String::new(),
            task: ModelTask::Guide,
        },
        Some(name) if name.starts_with("model_") => Question::Model {
            file: input("file")?,
            task: match name {
                "model_run" => ModelTask::Run {
                    script: input("script")?,
                },
                "model_info" => ModelTask::Info,
                "model_look" => ModelTask::Look {
                    part: input("part").unwrap_or_default(),
                    from: input("from").unwrap_or_default(),
                },
                "model_undo" => ModelTask::Undo,
                "model_export" => ModelTask::Export { to: input("to")? },
                "model_render" => {
                    let mut still = Still::default();
                    for (name, _) in Still::INPUTS {
                        let value = params.get("arguments").and_then(|a| a.get(name));
                        // Some programs send numbers as they are and some as text.
                        let value = value.filter(|value| !value.is_null()).map(|value| {
                            let text = value.as_str().map(str::to_owned);
                            text.unwrap_or_else(|| value.to_string())
                        });
                        still.set(name, &value.unwrap_or_default())?;
                    }
                    ModelTask::Render(still)
                }
                _ => return Err("There is no such tool.".into()),
            },
        },
        _ => return Err("There is no such tool.".into()),
    })
}

/// The answer to one message; notifications have none.
fn answer(line: &str, ask: Ask, opened: Opened, offer: Offer) -> Option<JsonValue> {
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
                    ask(Question::Introduce, opened)
                        .unwrap_or_else(|error| error)
                        .into(),
                ),
            ])
        }
        "ping" => JsonValue::object([]),
        "tools/list" => JsonValue::object([("tools", tools(offer))]),
        "tools/call" => {
            let (text, failed) = match question(params).and_then(|question| ask(question, opened)) {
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

/// The connections of the calls that are being answered, by the id of their request. A call that was
/// cancelled is gone.
#[derive(Default)]
struct Open(Mutex<HashMap<String, Option<Conn>>>);

impl Open {
    fn calls(&self) -> MutexGuard<'_, HashMap<String, Option<Conn>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn opened(&self, id: &str, conn: &Conn) {
        match self.calls().get_mut(id) {
            Some(call) => *call = Some(conn.clone()),
            None => conn.close(),
        }
    }

    fn cancel(&self, id: &str) {
        if let Some(Some(conn)) = self.calls().remove(id) {
            conn.close();
        }
    }
}

/// Answers on the standard streams until they close. Each request has a thread of its own, because a
/// command on a device can take long.
pub fn serve(ask: Ask, offer: Offer) -> Result<(), String> {
    let open = Open::default();
    let out = Mutex::new(std::io::stdout());
    std::thread::scope(|scope| {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let message = JsonValue::parse(&line).ok();
            let part = |name: &str| message.as_ref().and_then(|message| message.get(name));
            if part("method").and_then(JsonValue::as_str) == Some("notifications/cancelled") {
                if let Some(id) = part("params").and_then(|params| params.get("requestId")) {
                    open.cancel(&id.to_string());
                }
                continue;
            }
            let id = part("id").map(JsonValue::to_string).unwrap_or_default();
            open.calls().insert(id.clone(), None);
            let (open, out) = (&open, &out);
            scope.spawn(move || {
                let answer = answer(&line, ask, &mut |conn| open.opened(&id, conn), offer);
                let was_open = open.calls().remove(&id).is_some();
                if let Some(message) = answer.filter(|_| was_open) {
                    let mut out = out.lock().unwrap_or_else(PoisonError::into_inner);
                    drop(writeln!(out, "{message}").and_then(|()| out.flush()));
                }
            });
        }
        let ids: Vec<String> = open.calls().keys().cloned().collect();
        ids.iter().for_each(|id| open.cancel(id));
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(line: &str) -> Option<JsonValue> {
        let ask = |question, _: Opened| match question {
            Question::Send { to, text } => Ok(format!("{to}: {text}")),
            Question::Run {
                device,
                command,
                folder,
                minutes,
            } => Ok(format!("{device} {command} {folder} {minutes}")),
            Question::OpenPage { file } => Ok(format!("open {file}")),
            Question::ClosePage { file } => Ok(format!("close {file}")),
            Question::Model { file, task } => Ok(format!("{file} {task:?}")),
            Question::Introduce => Ok("You are one.\nWelcome.".into()),
            _ => Err("no".into()),
        };
        let offer = Offer {
            team: true,
            devices: true,
            pages: true,
            models: true,
        };
        answer(line, &ask, &mut |_| {}, offer)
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
        assert_eq!(tools.expect("tools").items().len(), FREE.len() + 5);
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
            call(r#"{"name":"open_page","arguments":{"file":"a.html"}}"#),
            (Some("open a.html".into()), Some(false))
        );
        assert_eq!(call(r#"{"name":"open_page"}"#).1, Some(true));
        assert_eq!(
            call(r#"{"name":"close_page"}"#),
            (Some("close ".into()), Some(false))
        );
        assert_eq!(
            call(r#"{"name":"model_look","arguments":{"file":"a.blend","from":"top"}}"#).0,
            Some(r#"a.blend Look { part: "", from: "top" }"#.into())
        );
        assert_eq!(
            call(r#"{"name":"model_run","arguments":{"file":"a.blend"}}"#).1,
            Some(true)
        );
        let render = r#"{"name":"model_render","arguments":{"file":"a.blend","style":"ink","lens":35,"size":"800x600","ground":true,"seed":null}}"#;
        let still = Still {
            style: "ink".into(),
            lens: 35.0,
            width: 800,
            height: 600,
            ground: true,
            ..Still::default()
        };
        let wanted = format!("a.blend {:?}", ModelTask::Render(still));
        assert_eq!(call(render).0, Some(wanted));
        for wrong in [r#""style":"oil""#, r#""size":"9x9""#, r#""lens":1"#] {
            let call = call(&format!(
                r#"{{"name":"model_render","arguments":{{"file":"a.blend",{wrong}}}}}"#
            ));
            assert_eq!(call.1, Some(true), "{wrong}");
        }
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

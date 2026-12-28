//! Strata tool declarations, validation and the streaming conversation.

use crate::{
    Error,
    action::{Action, MAX_BYTES},
};
use g1::llm::{Cancel, Client, DeJson, Event, FinishReason, Message, Request, Schema, Tool};

const SYSTEM_PROMPT: &str = include_str!("../guides/tessos.md");
/// Where `tess-source` puts TessOS's documentation.
pub(crate) const DOCS: &str = "/usr/share/tessos/source/docs";
/// The most calls in a row that repeat the one before or only read a guide, which nobody approves.
/// Other calls have no limit, since the owner sees each one.
const IDLE_CALLS: usize = 16;

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Install {
    package: String,
}

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Guide {
    topic: String,
}

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Shell {
    command: String,
}

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct ReadFile {
    path: String,
}

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct WriteFile {
    path: String,
    content: String,
}

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Translate {
    /// BCP-47 language tag, such as "nl", "de", "fr" or "pt-BR".
    language: String,
    /// Set this language active in .config/tessos/language.conf once written (defaults to true).
    activate: Option<bool>,
}

/// Live events emitted while a turn is streaming and executing tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Text(String),
    Reasoning(String),
    ToolStart { name: String, preview: String },
    ToolDone { name: String, output: String },
}

fn script(call: &g1::llm::ToolCall) -> Result<String, Error> {
    let Shell { command } = call.args()?;
    if command.trim().is_empty() || command.contains('\0') || command.len() > MAX_BYTES {
        return Err(Error::Invalid);
    }
    Ok(command)
}

fn action(call: &g1::llm::ToolCall) -> Result<Action, Error> {
    match call.name.as_str() {
        "install_package" => {
            let Install { package } = call.args()?;
            if !valid_package(&package) {
                return Err(Error::Invalid);
            }
            Ok(Action::Install(package))
        }
        "remove_package" => {
            let Install { package } = call.args()?;
            if !valid_package(&package) {
                return Err(Error::Invalid);
            }
            Ok(Action::Remove(package))
        }
        "guide" => {
            let Guide { topic } = call.args()?;
            Ok(Action::Guide(topic))
        }
        "shell" => Ok(Action::Shell(script(call)?)),
        "run_command" => Ok(Action::Run(script(call)?)),
        "read_file" => Ok(Action::Read(call.args::<ReadFile>()?.path)),
        "write_file" => {
            let WriteFile { path, content } = call.args()?;
            if content.len() > MAX_BYTES {
                return Err(Error::Invalid);
            }
            Ok(Action::Write(path, content))
        }
        "translate" => {
            let Translate { language, activate } = call.args()?;
            if !crate::translate::valid_language(&language) {
                return Err(Error::Invalid);
            }
            Ok(Action::Translate {
                language,
                activate: activate.unwrap_or(true),
            })
        }
        _ => Err(Error::Invalid),
    }
}

pub fn valid_package(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
}

fn tools() -> Vec<Tool> {
    vec![
        Tool::new::<Install>(
            "install_package",
            "Install one Arch repository package by name",
        ),
        Tool::new::<Install>(
            "remove_package",
            "Uninstall one package and the dependencies only it needs",
        ),
        Tool::new::<Guide>(
            "guide",
            "Read TessOS's documentation on a topic: agent, appimage, aur, bar, chat, cli, clipboard, \
             desktop, files, gpu, models, notifications, oled, plugins, proton, search, settings, \
             setup, shell, snip, store, strata, switch, tasks, translations, vault, vm or wallpaper.",
        ),
        Tool::new::<Shell>(
            "run_command",
            "Run a Bash command as the owner in their desktop session to change settings or act. \
             Cannot use sudo.",
        ),
        Tool::new::<Shell>(
            "shell",
            "Run a noninteractive Bash inspection command as the owner. Return status and output.",
        ),
        Tool::new::<ReadFile>(
            "read_file",
            "Read a UTF-8 file up to 16 KiB by relative path.",
        ),
        Tool::new::<WriteFile>(
            "write_file",
            "Create or replace a UTF-8 file by relative path with its complete content, up to 16 KiB.",
        ),
        Tool::new::<Translate>(
            "translate",
            "Create or update a TessOS interface translation in ~/.config/tessos/translations/<language>.json from the English catalog and optionally activate it.",
        ),
    ]
}

/// A multi-turn Tess conversation shared by the CLI and the desktop widget.
#[derive(Debug, Clone)]
pub struct Conversation {
    messages: Vec<Message>,
}

impl Default for Conversation {
    fn default() -> Conversation {
        Conversation::new()
    }
}

impl Conversation {
    pub fn new() -> Conversation {
        Conversation {
            messages: vec![Message::system(SYSTEM_PROMPT)],
        }
    }

    pub fn from_history(history: &[(bool, String)]) -> Conversation {
        let mut conversation = Conversation::new();
        for (is_user, text) in history {
            conversation.messages.push(if *is_user {
                Message::user(text.clone())
            } else {
                Message::assistant(text.clone())
            });
        }
        conversation
    }

    /// Sends `prompt` to the model, streaming text/reasoning and calling `execute` for each
    /// validated tool action. A turn that fails is left out of the conversation, which would
    /// otherwise hold calls without results.
    pub fn send(
        &mut self,
        client: &Client,
        prompt: String,
        cancel: Option<Cancel>,
        mut on_event: impl FnMut(StreamEvent),
        mut execute: impl FnMut(Action) -> Result<String, Error>,
    ) -> Result<String, Error> {
        let before = self.messages.len();
        let result = self.turn(client, prompt, cancel, &mut on_event, &mut execute);
        if result.is_err() {
            self.messages.truncate(before);
        }
        result
    }

    fn turn(
        &mut self,
        client: &Client,
        prompt: String,
        cancel: Option<Cancel>,
        on_event: &mut dyn FnMut(StreamEvent),
        execute: &mut dyn FnMut(Action) -> Result<String, Error>,
    ) -> Result<String, Error> {
        self.messages.push(Message::user(prompt));
        let mut idle = 0;
        let mut last = None;
        loop {
            let request = Request {
                messages: self.messages.clone(),
                tools: tools(),
                cancel: cancel.clone().unwrap_or_default(),
                ..Default::default()
            };
            let reply = client.chat_stream(&request, |event| match event {
                Event::Text(chunk) => on_event(StreamEvent::Text(chunk)),
                Event::Reasoning(chunk) => on_event(StreamEvent::Reasoning(chunk)),
                Event::ToolCall { .. } => {}
            })?;
            match reply.finish_reason {
                FinishReason::Stop
                    if reply.tool_calls.is_empty() && !reply.text.trim().is_empty() =>
                {
                    let text = reply.text.clone();
                    self.messages.push(reply.message());
                    return Ok(text);
                }
                FinishReason::ToolCalls if !reply.tool_calls.is_empty() => {}
                _ => return Err(Error::Incomplete),
            }
            self.messages.push(reply.message());
            for call in &reply.tool_calls {
                let act = action(call)?;
                let this = Some((call.name.clone(), call.arguments.clone()));
                if matches!(act, Action::Guide(_)) || this == last {
                    idle += 1;
                } else {
                    idle = 0;
                }
                last = this;
                if idle > IDLE_CALLS {
                    return Err(Error::Limit);
                }
                let preview = act.preview();
                on_event(StreamEvent::ToolStart {
                    name: call.name.clone(),
                    preview,
                });
                let result = execute(act)?;
                on_event(StreamEvent::ToolDone {
                    name: call.name.clone(),
                    output: result.clone(),
                });
                self.messages.push(Message::tool_result(call, result));
            }
        }
    }
}

/// Runs a single-turn session (used by the `tess-agent` CLI).
pub fn ask(
    client: &Client,
    prompt: String,
    execute: impl FnMut(Action) -> Result<String, Error>,
) -> Result<String, Error> {
    let mut conv = Conversation::new();
    conv.send(client, prompt, None, |_| {}, execute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{FakeReply, FakeServer, JsonValue};

    fn install() -> FakeReply {
        FakeReply::tool_call("install_package", r#"{"package":"htop"}"#)
    }

    #[test]
    fn only_the_call_is_executed_and_answered() {
        let server =
            FakeServer::start(vec![install(), FakeReply::text("Installed.")]).expect("server");
        let mut commands = Vec::new();
        let reply = ask(
            &Client::new(server.options()),
            "install htop".into(),
            |args| {
                commands.push(args.preview());
                Ok("Command succeeded.".into())
            },
        )
        .expect("session");
        assert_eq!(
            commands,
            ["Run as root: /usr/bin/pacman -S --needed -- htop"]
        );
        assert_eq!(reply, "Installed.");
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        let Some(JsonValue::Array(messages)) = requests[1].get("messages") else {
            panic!("missing messages")
        };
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
    fn multi_turn_conversation_streams_without_actions() {
        let server = FakeServer::start(vec![
            FakeReply::text("Hello there!"),
            FakeReply::text("Second answer."),
        ])
        .expect("server");
        let client = Client::new(server.options());
        let mut conv = Conversation::new();
        let mut streamed = String::new();
        let first = conv
            .send(
                &client,
                "hi".into(),
                None,
                |ev| {
                    if let StreamEvent::Text(chunk) = ev {
                        streamed.push_str(&chunk);
                    }
                },
                |_| panic!("nothing to approve"),
            )
            .expect("first turn");
        assert_eq!(first, "Hello there!");
        assert_eq!(streamed, "Hello there!");

        let second = conv
            .send(&client, "next".into(), None, |_| {}, |_| Ok("ok".into()))
            .expect("second turn");
        assert_eq!(second, "Second answer.");
    }

    #[test]
    fn a_refused_turn_is_forgotten() {
        let server = FakeServer::start(vec![install(), FakeReply::text("Fine.")]).expect("server");
        let client = Client::new(server.options());
        let mut conv = Conversation::new();
        let result = conv.send(
            &client,
            "install htop".into(),
            None,
            |_| {},
            |_| Err(Error::Declined),
        );
        assert!(matches!(result, Err(Error::Declined)));
        conv.send(&client, "hi".into(), None, |_| {}, |_| Ok("ok".into()))
            .expect("next turn");
        let requests = server.requests();
        let Some(JsonValue::Array(messages)) = requests[1].get("messages") else {
            panic!("missing messages")
        };
        assert_eq!(messages.len(), 2);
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
            FakeReply::tool_call("unknown", r#"{"package":"htop"}"#),
            FakeReply::tool_call("install_package", r#"{"package":"--help"}"#),
        ] {
            let server = FakeServer::start(vec![reply]).expect("server");
            let result = ask(
                &Client::new(server.options()),
                "install htop".into(),
                |_| panic!("nothing to run"),
            );
            assert!(matches!(result, Err(Error::Invalid)));
        }
    }

    /// The calls that run before the turn ends, and how it ends.
    fn run(replies: Vec<FakeReply>) -> (usize, Result<String, Error>) {
        let server = FakeServer::start(replies).expect("server");
        let mut calls = 0;
        let result = ask(&Client::new(server.options()), "go".into(), |_| {
            calls += 1;
            Ok("simulated".into())
        });
        (calls, result)
    }

    #[test]
    fn a_long_task_runs_to_its_end() {
        let count = 5 * IDLE_CALLS;
        let mut replies: Vec<FakeReply> = (0..count)
            .map(|i| FakeReply::tool_call("shell", format!(r#"{{"command":"echo {i}"}}"#)))
            .collect();
        replies.push(FakeReply::text("Done."));
        let (calls, result) = run(replies);
        assert_eq!(calls, count);
        assert_eq!(result.expect("answer"), "Done.");
    }

    #[test]
    fn a_stuck_model_is_stopped() {
        let (calls, result) = run((0..2 * IDLE_CALLS).map(|_| install()).collect());
        assert!(matches!(result, Err(Error::Limit)));
        assert_eq!(calls, IDLE_CALLS + 1);

        let guide = |i| {
            let topic = ["themes", "index"][i % 2];
            FakeReply::tool_call("guide", format!(r#"{{"topic":"{topic}"}}"#))
        };
        let (calls, result) = run((0..2 * IDLE_CALLS).map(guide).collect());
        assert!(matches!(result, Err(Error::Limit)));
        assert_eq!(calls, IDLE_CALLS);
    }

    #[test]
    fn translate_tool_validates_language_and_defaults_activate_true() {
        let server = FakeServer::start(vec![
            FakeReply::tool_call("translate", r#"{"language":"nl"}"#),
            FakeReply::text("Done."),
        ])
        .expect("server");
        let mut seen = Vec::new();
        let reply = ask(&Client::new(server.options()), "Dutch".into(), |act| {
            seen.push(act);
            Ok("Wrote translations.".into())
        })
        .expect("session");
        assert_eq!(reply, "Done.");
        assert_eq!(
            seen,
            [Action::Translate {
                language: "nl".into(),
                activate: true,
            }]
        );

        for bad in [r#"{"language":"en"}"#, r#"{"language":"../nl"}"#] {
            let server =
                FakeServer::start(vec![FakeReply::tool_call("translate", bad)]).expect("server");
            let result = ask(&Client::new(server.options()), "bad".into(), |_| {
                panic!("nothing to run")
            });
            assert!(matches!(result, Err(Error::Invalid)), "{bad}");
        }
    }
}

//! What an AI is doing while it works: its part of the job, its thoughts, the page it reads and the
//! text so far. The job's thread writes it and the window shows it.

use g1::llm::JsonValue;
use g1::ui::Waker;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Part {
    /// The editor prepares a scene for the writer.
    Brief,
    Chapter,
    #[default]
    Page,
    Review,
    /// A new session looks for mistakes in a written chapter.
    Check,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Doing {
    /// Nothing has come back yet.
    #[default]
    Waiting,
    Thinking,
    /// The page's name, or empty when the program doesn't say.
    Reading(String),
    Writing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Now {
    pub part: Part,
    /// This part and how many there are.
    pub step: (usize, usize),
    pub provider: usize,
    pub doing: Doing,
    pub thought: String,
    pub text: String,
}

/// Something an AI reported.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum News {
    /// A new message begins, so the text before it was not the answer.
    Message,
    Thought(String),
    Reading(String),
    Text(String),
    /// The whole answer.
    Answer(String),
    Failed(String),
}

#[derive(Clone, Default)]
pub(crate) struct Progress {
    now: Arc<Mutex<Now>>,
    waker: Waker,
}

impl Progress {
    pub(crate) fn new(waker: Waker) -> Progress {
        Progress {
            now: Arc::default(),
            waker,
        }
    }

    pub(crate) fn now(&self) -> Now {
        self.now
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn change(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.now.lock().unwrap_or_else(PoisonError::into_inner));
        self.waker.wake();
    }

    pub(crate) fn begin(&self, part: Part, step: (usize, usize), provider: usize) {
        self.change(|now| {
            *now = Now {
                part,
                step,
                provider,
                ..Now::default()
            };
        });
    }

    pub(crate) fn tell(&self, news: &News) {
        self.change(|now| match news {
            News::Message => {
                now.text.clear();
                now.thought.clear();
            }
            News::Thought(piece) => {
                now.doing = Doing::Thinking;
                now.thought.push_str(piece);
            }
            News::Reading(page) => now.doing = Doing::Reading(page.clone()),
            News::Text(piece) => {
                now.doing = Doing::Writing;
                now.text.push_str(piece);
            }
            News::Answer(text) => {
                now.doing = Doing::Writing;
                now.text.clone_from(text);
            }
            News::Failed(_) => {}
        });
    }
}

/// The name of a page from its path.
pub(crate) fn page_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name).to_owned()
}

fn at<'a>(value: &'a JsonValue, path: &[&str]) -> Option<&'a JsonValue> {
    path.iter().try_fold(value, |value, key| value.get(key))
}

fn text(value: &JsonValue, path: &[&str]) -> String {
    at(value, path)
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// What a line of a CLI's JSON output says. Programs add kinds of lines, so unknown ones say nothing.
pub(crate) fn news(provider: usize, line: &str) -> Vec<News> {
    let Ok(line) = JsonValue::parse(line) else {
        return Vec::new();
    };
    match provider {
        1 => codex(&line),
        2 => agy(&line),
        _ => claude(&line),
    }
}

fn claude(line: &JsonValue) -> Vec<News> {
    match text(line, &["type"]).as_str() {
        "stream_event" => match text(line, &["event", "type"]).as_str() {
            "message_start" => vec![News::Message],
            "content_block_delta" => match text(line, &["event", "delta", "type"]).as_str() {
                "text_delta" => vec![News::Text(text(line, &["event", "delta", "text"]))],
                "thinking_delta" => {
                    vec![News::Thought(text(line, &["event", "delta", "thinking"]))]
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        },
        "assistant" => at(line, &["message", "content"])
            .map_or(&[][..], JsonValue::items)
            .iter()
            .filter(|block| text(block, &["type"]) == "tool_use")
            .map(|call| News::Reading(page_name(&text(call, &["input", "file_path"]))))
            .collect(),
        "result" => {
            let answer = text(line, &["result"]);
            let failed = at(line, &["is_error"]).and_then(JsonValue::as_bool) == Some(true);
            vec![if failed {
                News::Failed(answer)
            } else {
                News::Answer(answer)
            }]
        }
        _ => Vec::new(),
    }
}

fn codex(line: &JsonValue) -> Vec<News> {
    let item = text(line, &["item", "type"]);
    match (text(line, &["type"]).as_str(), item.as_str()) {
        ("item.started", "command_execution") => vec![News::Reading(String::new())],
        ("item.completed", "reasoning") => {
            vec![News::Message, News::Thought(text(line, &["item", "text"]))]
        }
        ("item.completed", "agent_message") => {
            let said = text(line, &["item", "text"]);
            if text(line, &["item", "phase"]) == "commentary" {
                vec![News::Message, News::Thought(said)]
            } else {
                vec![News::Answer(said)]
            }
        }
        ("turn.failed", _) => vec![News::Failed(text(line, &["error", "message"]))],
        _ => Vec::new(),
    }
}

fn agy(line: &JsonValue) -> Vec<News> {
    match text(line, &["event"]).as_str() {
        "step_update" => match text(line, &["step_update", "step_type"]).as_str() {
            "tool" => {
                let path = ["step_update", "tool_info", "parameters", "Path"];
                vec![News::Message, News::Reading(page_name(&text(line, &path)))]
            }
            "agent_response" => {
                let piece = text(line, &["step_update", "text_delta"]);
                if piece.is_empty() {
                    Vec::new()
                } else {
                    vec![News::Text(piece)]
                }
            }
            _ => Vec::new(),
        },
        "result" => vec![if text(line, &["result", "status"]) == "SUCCESS" {
            News::Answer(text(line, &["result", "response"]))
        } else {
            News::Failed(text(line, &["result", "error"]))
        }],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(provider: usize, lines: &[&str]) -> Vec<News> {
        lines.iter().flat_map(|line| news(provider, line)).collect()
    }

    #[test]
    fn every_program_tells_what_it_reads_and_writes() {
        let reading = News::Reading("ABC".into());
        let answer = News::Answer("Dark.".into());
        assert_eq!(
            all(
                3,
                &[
                    r#"{"type":"system","subtype":"init"}"#,
                    r#"{"type":"stream_event","event":{"type":"message_start"}}"#,
                    r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"Hm"}}}"#,
                    r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"{"}}}"#,
                    r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"/tmp/Series/World/ABC.md"}}]}}"#,
                    r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Da"}}}"#,
                    r#"{"type":"result","is_error":false,"result":"Dark."}"#,
                ],
            ),
            [
                News::Message,
                News::Thought("Hm".into()),
                reading.clone(),
                News::Text("Da".into()),
                answer.clone(),
            ]
        );
        assert_eq!(
            all(
                1,
                &[
                    r#"{"type":"item.completed","item":{"type":"agent_message","text":"First ABC.","phase":"commentary"}}"#,
                    r#"{"type":"item.started","item":{"type":"command_execution","command":"cat ABC.md"}}"#,
                    r#"{"type":"item.completed","item":{"type":"agent_message","text":"Dark.","phase":"final_answer"}}"#,
                ],
            ),
            [
                News::Message,
                News::Thought("First ABC.".into()),
                News::Reading(String::new()),
                answer.clone(),
            ]
        );
        assert_eq!(
            all(
                2,
                &[
                    r#"{"event":"step_update","step_update":{"step_type":"agent_response","state":"DONE"}}"#,
                    r#"{"event":"step_update","step_update":{"step_type":"tool","tool_info":{"parameters":{"Path":"/tmp/Series/World/ABC.md"}}}}"#,
                    r#"{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"Da"}}"#,
                    r#"{"event":"result","result":{"status":"SUCCESS","response":"Dark."}}"#,
                ],
            ),
            [News::Message, reading, News::Text("Da".into()), answer]
        );
        let failed = [News::Failed("No credit".into())];
        let lines = [
            (
                1,
                r#"{"type":"turn.failed","error":{"message":"No credit"}}"#,
            ),
            (
                2,
                r#"{"event":"result","result":{"status":"ERROR","error":"No credit"}}"#,
            ),
            (
                3,
                r#"{"type":"result","is_error":true,"result":"No credit"}"#,
            ),
        ];
        for (provider, line) in lines {
            assert_eq!(news(provider, line), failed);
            assert!(news(provider, "Warning: not JSON").is_empty());
        }
    }
}

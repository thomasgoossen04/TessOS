//! What the programs say about themselves: how much of the owner's plan is left, and which models they
//! have. Each is asked with a command of its own, which uses no model.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use g1::llm::JsonValue;
use g1::proc::{Options, capture, spawn};
use g1::uic::{tr, trn};

use crate::kind::Kind;

const PATIENCE: Duration = Duration::from_secs(30);

/// One limit of a plan.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Limit {
    pub name: String,
    /// What is left, from 0 to 1.
    pub left: f32,
    /// When it is full again, as a sentence, if the program says so.
    pub resets: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// What `--model` takes.
    pub id: String,
    pub name: String,
    /// The reasoning efforts it takes, if the program names them.
    pub efforts: Vec<String>,
}

impl Model {
    fn new(id: &str, name: &str) -> Model {
        Model {
            id: id.into(),
            name: name.into(),
            efforts: Vec::new(),
        }
    }
}

/// Runs `program` in the owner's home, where no project changes what it says.
fn command(program: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env_remove("CLAUDECODE")
        .current_dir(std::env::var_os("HOME").map_or_else(std::env::temp_dir, PathBuf::from));
    command
}

fn options() -> Options {
    Options {
        timeout: Some(PATIENCE),
        ..Options::default()
    }
}

fn ask(program: &Path, arguments: &[&str]) -> Result<String, String> {
    let output = capture(command(program, arguments), options()).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() {
        return Ok(text);
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    let said = [errors.trim(), &text].into_iter().find(|s| !s.is_empty());
    let line = said.and_then(|said| said.lines().last());
    Err(line.map_or_else(|| tr!("It stopped with an error."), str::to_owned))
}

/// Asks the server of Codex, which ends when its input does and so is kept open until it answers.
fn ask_codex(program: &Path, method: &str) -> Result<JsonValue, String> {
    let mut command = command(program, &["app-server"]);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Dropping it ends it.
    let mut child = spawn(command, options()).map_err(|e| e.to_string())?;
    let (Some(mut input), Some(output)) = (child.take_stdin(), child.take_stdout()) else {
        return Err(tr!("It has no input."));
    };
    let client = JsonValue::object([
        ("name", "tess-code".into()),
        ("version", env!("CARGO_PKG_VERSION").into()),
    ]);
    let request = |id: u64, method: &str, params: JsonValue| {
        JsonValue::object([
            ("id", id.into()),
            ("method", method.into()),
            ("params", params),
        ])
    };
    let hello = request(1, "initialize", JsonValue::object([("clientInfo", client)]));
    let ready = JsonValue::object([("method", "initialized".into())]);
    let question = request(2, method, JsonValue::object([]));
    writeln!(input, "{hello}\n{ready}\n{question}").map_err(|e| e.to_string())?;

    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let lines = BufReader::new(output).lines().map_while(Result::ok);
        let answer = lines
            .filter_map(|line| JsonValue::parse(&line).ok())
            .find(|line| line.get("id").and_then(JsonValue::as_u64) == Some(2));
        drop(send.send(answer));
    });
    let answer = receive.recv_timeout(PATIENCE).ok().flatten();
    let answer = answer.ok_or_else(|| tr!("It doesn't answer."))?;
    if let Some(result) = answer.get("result") {
        return Ok(result.clone());
    }
    let error = answer.get("error").and_then(|error| error.get("message"));
    let error = error.and_then(JsonValue::as_str);
    Err(error.map_or_else(|| tr!("It doesn't answer."), str::to_owned))
}

/// What is left of the owner's plan with `kind`.
pub(crate) fn limits(kind: &Kind, program: &Path) -> Result<Vec<Limit>, String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let limits = match kind {
        Kind::Claude => {
            let arguments = [
                "-p",
                "/usage",
                "--output-format",
                "json",
                "--no-session-persistence",
                "--strict-mcp-config",
                "--settings",
                r#"{"disableAllHooks":true}"#,
            ];
            let answer = parse(&ask(program, &arguments)?)?;
            let text = answer.get("result").and_then(JsonValue::as_str);
            let text = text.unwrap_or_default();
            let limits = claude_limits(text);
            if limits.is_empty() {
                return Err(text
                    .lines()
                    .next()
                    .map_or_else(|| tr!("It says nothing."), str::to_owned));
            }
            limits
        }
        Kind::Codex => codex_limits(&ask_codex(program, "account/rateLimits/read")?, now),
        Kind::Antigravity => antigravity_limits(&parse(&ask(program, &["usage", "--json"])?)?, now),
        Kind::OpenCode | Kind::Own(_) => {
            return Err(tr!(
                "It can't say what is left. The provider of its models can."
            ));
        }
    };
    if limits.is_empty() {
        return Err(tr!("It names no limits for this account."));
    }
    Ok(limits)
}

/// The models `kind` offers.
pub(crate) fn models(kind: &Kind, program: &Path) -> Result<Vec<Model>, String> {
    match kind {
        Kind::Claude => Ok(claude_models()),
        Kind::Codex => Ok(codex_models(&ask_codex(program, "model/list")?)),
        Kind::Antigravity | Kind::OpenCode => Ok(listed_models(&ask(program, &["models"])?)),
        Kind::Own(_) => Ok(Vec::new()),
    }
}

/// The models that the program called `id`, such as `codex`, offers. Claude Code's need no program
/// run; the others take a moment, so call it off the UI thread.
pub fn program_models(id: &str) -> Result<Vec<Model>, String> {
    let kind = Kind::from_id(id);
    if kind == Kind::Claude {
        return Ok(claude_models());
    }
    let program = kind
        .find()
        .ok_or_else(|| tr!("{program} isn't installed.", program = id))?;
    models(&kind, &program)
}

/// Claude Code has no command that lists them. These names stand for the latest of each.
pub(crate) fn claude_models() -> Vec<Model> {
    ["Fable", "Opus", "Sonnet", "Haiku"]
        .map(|name| Model::new(&name.to_lowercase(), name))
        .into()
}

fn parse(text: &str) -> Result<JsonValue, String> {
    JsonValue::parse(text).map_err(|_| tr!("Its answer can't be read."))
}

fn number(value: &JsonValue, key: &str) -> Option<f64> {
    value.get(key).and_then(JsonValue::as_f64)
}

fn text<'a>(value: &'a JsonValue, key: &str) -> &'a str {
    value
        .get(key)
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
}

/// Lines such as `Current session: 65% used · 2h of 5h · resets Dec 24, 5:30pm (Europe/Amsterdam)`.
fn claude_limits(text: &str) -> Vec<Limit> {
    let limit = |line: &str| {
        let (name, rest) = line.split_once(": ")?;
        let (used, rest) = rest.split_once("% used")?;
        let used: f32 = used.trim().parse().ok()?;
        let resets = rest.split_once("resets ").map(|(_, when)| {
            let when = when.split_once(" (").map_or(when, |(when, _)| when);
            tr!("Full again {when}", when = when.trim())
        });
        Some(Limit {
            name: name.trim().into(),
            left: (1.0 - used / 100.0).clamp(0.0, 1.0),
            resets: resets.unwrap_or_default(),
        })
    };
    text.lines().filter_map(limit).collect()
}

fn codex_limits(answer: &JsonValue, now: u64) -> Vec<Limit> {
    let one = answer.get("rateLimits").map(|limits| ("", limits));
    let all: Vec<(&str, &JsonValue)> = match answer.get("rateLimitsByLimitId") {
        Some(JsonValue::Object(all)) if !all.is_empty() => all
            .iter()
            .map(|(_, limits)| (text(limits, "limitName"), limits))
            .collect(),
        _ => one.into_iter().collect(),
    };
    let mut found = Vec::new();
    for (of, limits) in all {
        for window in ["primary", "secondary"] {
            let Some(window) = limits.get(window) else {
                continue;
            };
            let Some(used) = number(window, "usedPercent") else {
                continue;
            };
            let name = match number(window, "windowDurationMins").map(|m| m as u64) {
                Some(10080) => tr!("Week"),
                Some(minutes) if minutes % 1440 == 0 => {
                    trn!(minutes / 1440, "{n} day", "{n} days")
                }
                Some(minutes) if minutes % 60 == 0 => {
                    trn!(minutes / 60, "{n} hour", "{n} hours")
                }
                Some(minutes) => trn!(minutes, "{n} minute", "{n} minutes"),
                None => tr!("Limit"),
            };
            let resets = window.get("resetsAt").and_then(JsonValue::as_u64);
            found.push(Limit {
                name: if of.is_empty() {
                    name
                } else {
                    format!("{of}, {name}")
                },
                left: (1.0 - used as f32 / 100.0).clamp(0.0, 1.0),
                resets: resets.map(|at| until(at, now)).unwrap_or_default(),
            });
        }
    }
    found
}

fn antigravity_limits(answer: &JsonValue, now: u64) -> Vec<Limit> {
    let data = answer
        .get("command")
        .and_then(|command| command.get("data"));
    let groups = data.and_then(|data| data.get("groups"));
    let mut found = Vec::new();
    for group in groups.map_or(&[][..], JsonValue::items) {
        for bucket in group.get("buckets").map_or(&[][..], JsonValue::items) {
            let Some(left) = number(bucket, "remaining_fraction") else {
                continue;
            };
            let name = match text(bucket, "window") {
                "weekly" => tr!("Week"),
                "5h" => tr!("5 hours"),
                _ => text(bucket, "name")
                    .trim_end_matches(" Remaining")
                    .to_owned(),
            };
            let resets = seconds(text(bucket, "reset_time"));
            found.push(Limit {
                name: format!("{}, {name}", text(group, "name")),
                left: (left as f32).clamp(0.0, 1.0),
                resets: resets.map(|at| until(at, now)).unwrap_or_default(),
            });
        }
    }
    found
}

fn codex_models(answer: &JsonValue) -> Vec<Model> {
    let models = answer.get("data").map_or(&[][..], JsonValue::items);
    models
        .iter()
        .filter(|model| model.get("hidden").and_then(JsonValue::as_bool) != Some(true))
        .map(|model| {
            let efforts = model.get("supportedReasoningEfforts");
            Model {
                efforts: efforts
                    .map_or(&[][..], JsonValue::items)
                    .iter()
                    .map(|effort| text(effort, "reasoningEffort").to_owned())
                    .filter(|effort| !effort.is_empty())
                    .collect(),
                ..Model::new(text(model, "model"), text(model, "displayName"))
            }
        })
        .filter(|model| !model.id.is_empty())
        .collect()
}

/// A model on each line, with its name after a tab if it has one.
fn listed_models(text: &str) -> Vec<Model> {
    text.lines()
        .map(|line| {
            let (id, name) = line.split_once('\t').unwrap_or((line, line));
            Model::new(id.trim(), name.trim())
        })
        .filter(|model| !model.id.is_empty() && !model.id.contains(' '))
        .collect()
}

/// The seconds since 1970 of a time such as `2026-12-27T11:32:57Z`.
fn seconds(time: &str) -> Option<u64> {
    let (date, clock) = time.strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, mark| -> Option<Vec<u64>> {
        text.split(mark)
            .map(|part| part.split('.').next()?.parse().ok())
            .collect()
    };
    let (date, clock) = (numbers(date, '-')?, numbers(clock, ':')?);
    let (&[year, month, day], &[hour, minute, second]) = (&date[..], &clock[..]) else {
        return None;
    };
    if year < 1970 || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    // Years that start in March have their leap day at the end.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    Some((days - 719_468) * 86400 + hour * 3600 + minute * 60 + second)
}

fn until(at: u64, now: u64) -> String {
    let minutes = at.saturating_sub(now).div_ceil(60);
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        (0, 0) => tr!("Full again in {minutes} min", minutes = minutes),
        (0, _) => tr!(
            "Full again in {hours} h {minutes} min",
            hours = hours,
            minutes = minutes
        ),
        _ => tr!(
            "Full again in {days} d {hours} h",
            days = days,
            hours = hours
        ),
    }
}

/// What a simulation shows.
pub(crate) fn sample_limits(kind: &Kind) -> Result<Vec<Limit>, String> {
    let limit = |name: String, left, resets: String| Limit { name, left, resets };
    match kind {
        Kind::Claude => Ok(vec![
            limit(tr!("Current session"), 0.35, until(2 * 3600 + 13 * 60, 0)),
            limit(
                tr!("Current week (all models)"),
                0.57,
                until(24 * 3600 + 3 * 3600, 0),
            ),
        ]),
        Kind::Codex => Ok(vec![
            limit(tr!("5 hours"), 0.08, until(41 * 60, 0)),
            limit(tr!("Week"), 0.56, until(2 * 24 * 3600 + 20 * 3600, 0)),
        ]),
        Kind::Antigravity => Ok(vec![limit(
            format!("Gemini Models, {}", tr!("Week")),
            0.2,
            until(3 * 24 * 3600 + 3600, 0),
        )]),
        Kind::OpenCode | Kind::Own(_) => limits(kind, Path::new("")),
    }
}

pub(crate) fn sample_models(kind: &Kind) -> Vec<Model> {
    match kind {
        Kind::Claude => claude_models(),
        Kind::Own(_) => Vec::new(),
        _ => vec![
            Model::new("large", &tr!("Large")),
            Model::new("small", &tr!("Small")),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> JsonValue {
        JsonValue::parse(text).expect("json")
    }

    fn rounded(limits: &[Limit]) -> Vec<(&str, i32, &str)> {
        let percent = |left: f32| (left * 100.0).round() as i32;
        limits
            .iter()
            .map(|limit| {
                (
                    limit.name.as_str(),
                    percent(limit.left),
                    limit.resets.as_str(),
                )
            })
            .collect()
    }

    #[test]
    fn the_limits_of_each_program_are_read() {
        let claude = "You are using your subscription\n\nCurrent session: 65% used · 2h 22m of 5h · \
                      resets Dec 24, 5:30pm (Europe/Amsterdam)\nCurrent week (all models): 43% \
                      used\n\nLast 24h · 851 requests\n  76%  Start fresh: it helps";
        assert_eq!(
            rounded(&claude_limits(claude)),
            [
                ("Current session", 35, "Full again Dec 24, 5:30pm"),
                ("Current week (all models)", 57, ""),
            ]
        );
        let windows = r#"{"limitName":null,
            "primary":{"usedPercent":0,"windowDurationMins":300,"resetsAt":8000},
            "secondary":{"usedPercent":44,"windowDurationMins":10080,"resetsAt":200000}}"#;
        let expected = [
            ("5 hours", 100, "Full again in 1 h 57 min"),
            ("Week", 56, "Full again in 2 d 7 h"),
        ];
        let one = json(&format!(r#"{{"rateLimits":{windows}}}"#));
        assert_eq!(rounded(&codex_limits(&one, 1000)), expected);
        let all = json(&format!(
            r#"{{"rateLimits":{windows},"rateLimitsByLimitId":{{"codex":{windows}}}}}"#
        ));
        assert_eq!(rounded(&codex_limits(&all, 1000)), expected);
        let antigravity = json(
            r#"{"command":{"data":{"groups":[{"name":"Gemini","buckets":[
                {"name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.512,
                 "reset_time":"1970-01-01T00:20:00Z"},
                {"name":"Other Limit Remaining","window":"x","remaining_fraction":1}]}]}}}"#,
        );
        assert_eq!(
            rounded(&antigravity_limits(&antigravity, 0)),
            [
                ("Gemini, Week", 51, "Full again in 20 min"),
                ("Gemini, Other Limit", 100, ""),
            ]
        );
        assert!(codex_limits(&json("{}"), 0).is_empty());
        assert!(antigravity_limits(&json("{}"), 0).is_empty());
    }

    #[test]
    fn a_time_is_seconds_since_1970() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2000-02-29T12:00:01.5Z"), Some(951_825_601));
        assert_eq!(seconds("2026-12-27T11:32:57Z"), Some(1_798_371_177));
        for bad in ["", "2026-12-27", "2026-13-01T00:00:00Z", "x-y-zT1:2:3Z"] {
            assert_eq!(seconds(bad), None, "{bad}");
        }
    }

    #[test]
    fn models_are_listed_without_hidden_ones_and_other_lines() {
        let codex = json(
            r#"{"data":[{"model":"a-1","displayName":"A 1","hidden":false},
                {"model":"b","displayName":"B","hidden":true}]}"#,
        );
        assert_eq!(codex_models(&codex), [Model::new("a-1", "A 1")]);
        let listed = listed_models("Fetching available models...\na-high\tA (High)\nx/b\n");
        assert_eq!(
            listed,
            [Model::new("a-high", "A (High)"), Model::new("x/b", "x/b")]
        );
    }

    /// Asks the programs that are installed, which uses no model.
    #[test]
    #[ignore = "needs the programs"]
    fn installed_programs_answer() {
        for kind in Kind::KNOWN {
            if let Some(program) = kind.find() {
                let (limits, models) = (limits(&kind, &program), models(&kind, &program));
                drop(writeln!(
                    std::io::stdout(),
                    "{}: {limits:#?} {models:?}",
                    kind.name()
                ));
                assert!(kind == Kind::OpenCode || limits.is_ok());
                assert!(models.is_ok_and(|models| !models.is_empty()));
            }
        }
    }
}

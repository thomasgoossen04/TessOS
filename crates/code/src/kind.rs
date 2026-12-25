//! The agents the app starts: how each command line program gets the project's folders, the tools of
//! `tess-code mcp` and an earlier conversation.

use std::path::{Path, PathBuf};
use std::process::Command;

use g1::llm::JsonValue;
use tess_code_executor::mcp::{FREE, MINUTES, RUN};

/// The name the agents see the tools under.
const SERVER: &str = "team";
/// How long a tool may take, in seconds: a little more than a command on a device.
const PATIENCE: u64 = (*MINUTES.end() + 5) * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Claude,
    Codex,
    Antigravity,
    OpenCode,
    /// One the owner added, by its id. [`Own`] in the settings has the rest, and may be gone.
    Own(String),
}

/// A program the owner added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Own {
    /// Its name in files and for agents, without spaces.
    pub id: String,
    pub name: String,
    /// The program and its arguments.
    pub command: String,
    /// The arguments that go on with the last conversation of a folder. Without any, each start is a
    /// new conversation.
    pub resume: String,
}

/// What an agent is started with.
pub(crate) struct Launch<'a> {
    pub program: &'a Path,
    /// The owner's arguments for this program.
    pub extra: &'a [String],
    /// The model the owner chose for this agent, or nothing for the one the program would take.
    pub model: &'a str,
    /// The folder it runs in, then the project's others.
    pub folders: &'a [PathBuf],
    pub session: &'a str,
    /// Whether `session` is a conversation to go on with.
    pub resume: bool,
    /// The command of the tools.
    pub tools: &'a [String],
    /// Per-agent plugin directory outside the repositories, used by Antigravity.
    pub config_dir: Option<&'a Path>,
    /// The folder where the agent makes files for pages, which it may write to without asking.
    pub pages: Option<&'a Path>,
}

/// Writes an Antigravity plugin with persistent team rules under `root`.
pub(crate) fn write_antigravity_rules(root: &Path, rules: &str) -> Result<(), String> {
    let plugin = root.join(".agents/plugins/tess-code");
    let rules_dir = plugin.join("rules");
    std::fs::create_dir_all(&rules_dir)
        .map_err(|e| format!("can't create {}: {e}", rules_dir.display()))?;
    let manifest = JsonValue::object([("name", "tess-code".into())]);
    std::fs::write(plugin.join("plugin.json"), format!("{manifest}\n"))
        .map_err(|e| format!("can't write plugin.json: {e}"))?;
    let rules_file = rules_dir.join("AGENTS.md");
    if rules.is_empty() {
        drop(std::fs::remove_file(&rules_file));
    } else {
        std::fs::write(&rules_file, rules)
            .map_err(|e| format!("can't write {}: {e}", rules_file.display()))?;
    }
    Ok(())
}

fn uuid() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/uuid")
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// A secret that names an agent to the app.
pub(crate) fn token() -> String {
    uuid()
}

/// The path of `program`, from `PATH` or the folders the installers of agents use, which a desktop
/// session doesn't have in its `PATH`. One with a `/` is a path itself.
pub(crate) fn find(program: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let is_program = |path: &PathBuf| path.is_file();
    if program.contains('/') {
        let path = match program.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => program.into(),
        };
        return Some(path).filter(is_program);
    }
    let own = [".local/bin", ".opencode/bin", ".bun/bin", ".npm-global/bin"];
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain(own.map(|dir| home.join(dir)))
        .map(|dir| dir.join(program))
        .find(is_program)
}

/// `arguments` without the options for a model, which some programs refuse to get twice.
fn without_model(arguments: &[String]) -> Vec<&String> {
    let mut kept = Vec::new();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        if argument == "--model" || argument == "-m" {
            arguments.next();
        } else if !argument.starts_with("--model=") {
            kept.push(argument);
        }
    }
    kept
}

impl Own {
    /// The path of its program and the arguments after it, or none when it isn't installed.
    pub(crate) fn start(&self, resume: bool) -> Option<(PathBuf, Vec<String>)> {
        let (program, arguments) = self.words(resume)?;
        Some((find(&program)?, arguments))
    }

    /// Its program as the owner wrote it, and the arguments after it.
    pub(crate) fn words(&self, resume: bool) -> Option<(String, Vec<String>)> {
        let mut words = self.command.split_whitespace();
        let program = words.next()?.to_owned();
        let resume = if resume { self.resume.as_str() } else { "" };
        let arguments = words.chain(resume.split_whitespace());
        Some((program, arguments.map(str::to_owned).collect()))
    }

    pub(crate) fn resumes(&self) -> bool {
        !self.resume.trim().is_empty()
    }
}

impl Kind {
    pub(crate) const COUNT: usize = 4;

    /// The programs whose flags are known here.
    pub(crate) const KNOWN: [Kind; Kind::COUNT] =
        [Kind::Claude, Kind::Codex, Kind::Antigravity, Kind::OpenCode];

    /// The name of its program, which files and agents' names use.
    pub(crate) fn id(&self) -> &str {
        match self {
            Kind::Claude => "claude",
            Kind::Codex => "codex",
            Kind::Antigravity => "agy",
            Kind::OpenCode => "opencode",
            Kind::Own(id) => id,
        }
    }

    /// What the owner reads; `Settings::name` knows the names of the owner's programs.
    pub(crate) fn name(&self) -> &str {
        match self {
            Kind::Claude => "Claude Code",
            Kind::Codex => "Codex",
            Kind::Antigravity => "Antigravity",
            Kind::OpenCode => "OpenCode",
            Kind::Own(id) => id,
        }
    }

    /// A program that isn't known counts as the owner's, so that its agents stay in their project.
    pub(crate) fn from_id(id: &str) -> Kind {
        let known = Kind::KNOWN.into_iter().find(|kind| kind.id() == id);
        known.unwrap_or_else(|| Kind::Own(id.into()))
    }

    /// Whether it takes the tools for one session. The others use the commands of `tess-code`.
    pub(crate) fn has_tools(&self) -> bool {
        matches!(self, Kind::Claude | Kind::Codex | Kind::OpenCode)
    }

    pub(crate) fn find(&self) -> Option<PathBuf> {
        find(self.id())
    }

    /// A name for a conversation, for the programs that let their caller choose it.
    pub(crate) fn new_session(&self) -> String {
        match self {
            Kind::Claude => uuid(),
            Kind::OpenCode => format!("ses_{}", uuid().replace('-', "")),
            // These go on with the last conversation of their folder.
            Kind::Codex | Kind::Antigravity | Kind::Own(_) => "last".into(),
        }
    }

    pub(crate) fn command(&self, launch: &Launch) -> Command {
        let mut command = Command::new(launch.program);
        let others = launch.folders.get(1..).unwrap_or_default();
        let added = || others.iter().map(PathBuf::as_path).chain(launch.pages);
        let list = |words: &[String]| {
            JsonValue::Array(words.iter().map(|word| word.as_str().into()).collect())
        };
        let (program, arguments) = launch
            .tools
            .split_first()
            .map_or(("", &[][..]), |(first, rest)| (first.as_str(), rest));
        if *self == Kind::Codex && launch.resume {
            command.args(["resume", "--last"]);
        }
        if launch.model.is_empty() || matches!(self, Kind::Own(_)) {
            command.args(launch.extra);
        } else {
            command
                .args(without_model(launch.extra))
                .args(["--model", launch.model]);
        }
        match self {
            Kind::Claude => {
                let server =
                    JsonValue::object([("command", program.into()), ("args", list(arguments))]);
                let config =
                    JsonValue::object([("mcpServers", JsonValue::object([(SERVER, server)]))]);
                for folder in others {
                    command.arg("--add-dir").arg(folder);
                }
                let mut free = FREE.map(|tool| format!("mcp__{SERVER}__{tool}")).join(",");
                if let Some(pages) = launch.pages {
                    // With `--add-dir` it would ask whether to trust the folder. An absolute path
                    // starts with two slashes in a rule.
                    for tool in ["Read", "Edit"] {
                        free += &format!(",{tool}(/{}/**)", pages.display());
                    }
                }
                command
                    .arg("--mcp-config")
                    .arg(config.to_string())
                    // All but the one that runs commands, for which it asks.
                    .arg("--allowedTools")
                    .arg(free)
                    .arg(if launch.resume {
                        "--resume"
                    } else {
                        "--session-id"
                    })
                    .arg(launch.session)
                    .env("CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD", "1");
            }
            Kind::Codex => {
                // Values are TOML, whose strings and arrays of strings JSON writes the same way.
                let mut set = |key: &str, value: JsonValue| {
                    command
                        .arg("-c")
                        .arg(format!("mcp_servers.{SERVER}.{key}={value}"));
                };
                set("command", program.into());
                set("args", list(arguments));
                set("default_tools_approval_mode", "approve".into());
                set(&format!("tools.{RUN}.approval_mode"), "prompt".into());
                set("tool_timeout_sec", (PATIENCE as f64).into());
                for folder in added() {
                    command.arg("--add-dir").arg(folder);
                }
            }
            Kind::Antigravity => {
                for folder in added() {
                    command.arg("--add-dir").arg(folder);
                }
                if let Some(dir) = launch.config_dir {
                    command.arg("--add-dir").arg(dir);
                }
                if launch.resume {
                    command.arg("--continue");
                }
            }
            Kind::OpenCode => {
                let server = JsonValue::object([
                    ("type", "local".into()),
                    ("command", list(launch.tools)),
                    ("enabled", true.into()),
                    ("timeout", (PATIENCE as f64 * 1000.0).into()),
                ]);
                let run = format!("{SERVER}_{RUN}");
                let pages = launch.pages.map(|pages| {
                    let files = format!("{}/**", pages.display());
                    let allowed = JsonValue::object([(files.as_str(), "allow".into())]);
                    ("external_directory", allowed)
                });
                let asks = [(run.as_str(), "ask".into())].into_iter().chain(pages);
                let asks = JsonValue::object(asks);
                let config = JsonValue::object([
                    ("mcp", JsonValue::object([(SERVER, server)])),
                    ("permission", asks),
                ]);
                // Its shared background server would give every agent the same tools.
                command
                    .args(["--standalone", "--session", launch.session])
                    .env("OPENCODE_CONFIG_CONTENT", config.to_string());
            }
            Kind::Own(_) => {}
        }
        if let Some(folder) = launch.folders.first() {
            command.current_dir(folder);
        }
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(kind: Kind, resume: bool) -> Vec<String> {
        arguments_with(kind, resume, "")
    }

    fn arguments_with(kind: Kind, resume: bool, model: &str) -> Vec<String> {
        let launch = Launch {
            program: Path::new("agent"),
            extra: &["--model".into(), "best".into(), "--fast".into()],
            model,
            folders: &["/a".into(), "/b".into()],
            session: "S",
            resume,
            tools: &["tess-code".into(), "mcp".into(), "a \"b\"".into()],
            config_dir: Some(Path::new("/cfg")),
            pages: Some(Path::new("/run/pages")),
        };
        let command = kind.command(&launch);
        assert_eq!(command.get_current_dir(), Some(Path::new("/a")));
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_conversation_is_named_or_resumed() {
        assert!(arguments(Kind::Claude, false).ends_with(&["--session-id".into(), "S".into()]));
        assert!(arguments(Kind::Claude, true).ends_with(&["--resume".into(), "S".into()]));
        assert_eq!(arguments(Kind::Codex, true)[..2], ["resume", "--last"]);
        assert_ne!(arguments(Kind::Codex, false)[0], "resume");
        assert!(arguments(Kind::Antigravity, true).contains(&"--continue".into()));
        assert!(!arguments(Kind::Antigravity, false).contains(&"--continue".into()));
        assert!(
            arguments(Kind::Antigravity, false)
                .windows(2)
                .any(|w| w == ["--add-dir", "/cfg"])
        );
        assert_ne!(Kind::Claude.new_session(), Kind::Claude.new_session());
    }

    #[test]
    fn an_agent_writes_its_pages_without_asking() {
        for kind in [Kind::Codex, Kind::Antigravity] {
            let args = arguments(kind, false);
            let added = |w: &[String]| w == ["--add-dir", "/run/pages"];
            assert!(args.windows(2).any(added), "{args:?}");
        }
        let args = arguments(Kind::Claude, false);
        let rules = ",Read(//run/pages/**),Edit(//run/pages/**)";
        assert!(args.iter().any(|arg| arg.ends_with(rules)));
        assert!(!args.contains(&"/run/pages".into()), "it asks about those");
    }

    #[test]
    fn the_chosen_model_replaces_the_one_in_the_arguments() {
        for kind in Kind::KNOWN {
            for resume in [false, true] {
                let args = arguments_with(kind.clone(), resume, "small");
                let models = args.iter().filter(|arg| *arg == "--model").count();
                assert!(models == 1 && !args.contains(&"best".into()), "{args:?}");
                assert!(args.windows(2).any(|w| w == ["--model", "small"]));
                assert!(args.contains(&"--fast".into()));
            }
        }
        let given = ["-m", "a", "--model=b", "c"].map(str::to_owned);
        assert_eq!(without_model(&given), ["c"]);
    }

    #[test]
    fn antigravity_plugin_writes_valid_manifest_and_rules() {
        let dir = std::env::temp_dir().join(format!("tess-code-agy-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        write_antigravity_rules(&dir, "You are agy.\n").expect("write plugin");
        let plugin = dir.join(".agents/plugins/tess-code");
        let manifest = std::fs::read_to_string(plugin.join("plugin.json")).expect("manifest");
        assert_eq!(
            JsonValue::parse(&manifest)
                .expect("json")
                .get("name")
                .and_then(JsonValue::as_str),
            Some("tess-code")
        );
        let rules = std::fs::read_to_string(plugin.join("rules/AGENTS.md")).expect("rules");
        assert_eq!(rules, "You are agy.\n");
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn a_program_of_the_owner_is_its_command_and_resumes_when_told_how() {
        let mut own = Own {
            command: "/bin/sh  -c true".into(),
            ..Own::default()
        };
        let shell = PathBuf::from("/bin/sh");
        let words = |words: &[&str]| words.iter().map(|&w| w.to_owned()).collect::<Vec<_>>();
        assert!(!own.resumes());
        assert_eq!(
            own.start(true),
            Some((shell.clone(), words(&["-c", "true"])))
        );
        own.resume = "--continue".into();
        assert!(own.resumes());
        assert_eq!(
            own.start(false),
            Some((shell.clone(), words(&["-c", "true"])))
        );
        let resumed = words(&["-c", "true", "--continue"]);
        assert_eq!(own.start(true), Some((shell, resumed)));
        for missing in ["", "/nonexistent/agent", "~/nonexistent-agent"] {
            own.command = missing.into();
            assert_eq!(own.start(false), None, "{missing}");
        }
    }

    #[test]
    fn every_kind_gets_the_owners_arguments_and_claude_valid_json() {
        for kind in Kind::KNOWN.into_iter().chain([Kind::Own("qwen".into())]) {
            assert_eq!(Kind::from_id(kind.id()), kind);
            let args = arguments(kind.clone(), false);
            assert!(
                args.windows(2).any(|w| w == ["--model", "best"]),
                "{kind:?}"
            );
        }
        let args = arguments(Kind::Claude, false);
        let at = args
            .iter()
            .position(|a| a == "--mcp-config")
            .expect("config");
        let config = JsonValue::parse(&args[at + 1]).expect("json");
        let server = config.get("mcpServers").and_then(|s| s.get(SERVER));
        let words = server.and_then(|s| s.get("args")).expect("args").items();
        assert_eq!(words[1].as_str(), Some("a \"b\""));
    }
}

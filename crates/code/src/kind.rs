//! The agents the app starts: how each command line program gets the project's folders, the tools of
//! `tess-code mcp` and an earlier conversation.

use std::path::{Path, PathBuf};
use std::process::Command;

use g1::llm::JsonValue;

/// The name the agents see the tools under.
const SERVER: &str = "team";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Claude,
    Codex,
    Antigravity,
    OpenCode,
    Gemini,
}

/// What an agent is started with.
pub(crate) struct Launch<'a> {
    pub program: &'a Path,
    /// The owner's own arguments for this program.
    pub extra: &'a [String],
    /// The folder it runs in, then the project's others.
    pub folders: &'a [PathBuf],
    pub session: &'a str,
    /// Whether `session` is a conversation to go on with.
    pub resume: bool,
    /// The command of the tools.
    pub tools: &'a [String],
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

impl Kind {
    pub(crate) const ALL: [Kind; 5] = [
        Kind::Claude,
        Kind::Codex,
        Kind::Antigravity,
        Kind::OpenCode,
        Kind::Gemini,
    ];

    /// The name of its program, which files and agents' names use.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Codex => "codex",
            Kind::Antigravity => "agy",
            Kind::OpenCode => "opencode",
            Kind::Gemini => "gemini",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Claude => "Claude Code",
            Kind::Codex => "Codex",
            Kind::Antigravity => "Antigravity",
            Kind::OpenCode => "OpenCode",
            Kind::Gemini => "Gemini CLI",
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// Whether it takes the tools for one session. The others use the commands of `tess-code`.
    pub(crate) fn has_tools(self) -> bool {
        matches!(self, Kind::Claude | Kind::Codex | Kind::OpenCode)
    }

    /// The program, from `PATH` or the folders the installers of these programs use, which a desktop
    /// session doesn't have in its `PATH`.
    pub(crate) fn find(self) -> Option<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let own = [".local/bin", ".opencode/bin", ".bun/bin", ".npm-global/bin"];
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .chain(own.map(|dir| home.join(dir)))
            .map(|dir| dir.join(self.id()))
            .find(|path| path.is_file())
    }

    /// A name for a conversation, for the programs that let their caller choose it.
    pub(crate) fn new_session(self) -> String {
        match self {
            Kind::Claude | Kind::Gemini => uuid(),
            Kind::OpenCode => format!("ses_{}", uuid().replace('-', "")),
            // These go on with the last conversation of their folder.
            Kind::Codex | Kind::Antigravity => "last".into(),
        }
    }

    pub(crate) fn command(self, launch: &Launch) -> Command {
        let mut command = Command::new(launch.program);
        let others = launch.folders.get(1..).unwrap_or_default();
        let list = |words: &[String]| {
            JsonValue::Array(words.iter().map(|word| word.as_str().into()).collect())
        };
        let (program, arguments) = launch
            .tools
            .split_first()
            .map_or(("", &[][..]), |(first, rest)| (first.as_str(), rest));
        if self == Kind::Codex && launch.resume {
            command.args(["resume", "--last"]);
        }
        command.args(launch.extra);
        match self {
            Kind::Claude => {
                let server =
                    JsonValue::object([("command", program.into()), ("args", list(arguments))]);
                let config =
                    JsonValue::object([("mcpServers", JsonValue::object([(SERVER, server)]))]);
                for folder in others {
                    command.arg("--add-dir").arg(folder);
                }
                command
                    .arg("--mcp-config")
                    .arg(config.to_string())
                    .args(["--allowedTools", &format!("mcp__{SERVER}")])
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
                for folder in others {
                    command.arg("--add-dir").arg(folder);
                }
            }
            Kind::Antigravity => {
                for folder in others {
                    command.arg("--add-dir").arg(folder);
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
                ]);
                let config = JsonValue::object([("mcp", JsonValue::object([(SERVER, server)]))]);
                // Its shared background server would give every agent the same tools.
                command
                    .args(["--standalone", "--session", launch.session])
                    .env("OPENCODE_CONFIG_CONTENT", config.to_string());
            }
            Kind::Gemini => {
                for folder in others {
                    command.arg("--include-directories").arg(folder);
                }
                command
                    .arg(if launch.resume {
                        "--resume"
                    } else {
                        "--session-id"
                    })
                    .arg(launch.session);
            }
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
        let launch = Launch {
            program: Path::new("agent"),
            extra: &["--model".into(), "best".into()],
            folders: &["/a".into(), "/b".into()],
            session: "S",
            resume,
            tools: &["tess-code".into(), "mcp".into(), "a \"b\"".into()],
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
        assert_ne!(Kind::Claude.new_session(), Kind::Claude.new_session());
    }

    #[test]
    fn every_kind_gets_the_owners_arguments_and_claude_valid_json() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_id(kind.id()), Some(kind));
            let args = arguments(kind, false);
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

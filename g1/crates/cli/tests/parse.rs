//! Drives the derives through the public API.

use std::ffi::OsString;
use std::path::PathBuf;

use g1_cli::{Args, Commands, Error};

/// Manage a toy server.
///
/// Settings come from the command line.
#[derive(Args, Debug, PartialEq)]
#[cli(crate = g1_cli, name = "tool")]
struct Cli {
    /// Print more.
    #[arg(short = 'v')]
    verbose: bool,
    #[arg(short = 'c', value_name = "file")]
    config: Option<PathBuf>,
    #[command]
    command: Command,
}

#[derive(Commands, Debug, PartialEq)]
#[cli(crate = g1_cli)]
enum Command {
    /// Start the server.
    Serve(Serve),
    /// Show what runs.
    Status,
    /// Add users.
    AddUsers {
        #[arg(positional)]
        first: String,
        #[arg(positional)]
        rest: Vec<String>,
    },
    #[cli(name = "db")]
    Database(Database),
}

/// Start listening.
#[derive(Args, Debug, PartialEq)]
#[cli(crate = g1_cli)]
struct Serve {
    /// Port to listen on.
    #[arg(short = 'p', default = 8_080)]
    port: u16,
    #[arg(short = 'a', long = "allow")]
    allowed: Vec<String>,
    #[arg(short = 'q')]
    quiet: bool,
    #[arg(default = -1)]
    nice_level: i8,
    #[arg(positional)]
    root: Option<OsString>,
}

/// Work on the database.
#[derive(Args, Debug, PartialEq)]
#[cli(crate = g1_cli)]
struct Database {
    #[command]
    action: Option<Action>,
}

#[derive(Commands, Debug, PartialEq)]
#[cli(crate = g1_cli)]
enum Action {
    Wipe,
}

#[derive(Args, Debug)]
#[cli(crate = g1_cli, name = "copy")]
struct Copy {
    #[arg(short = 'h')]
    host: String,
    #[arg(positional)]
    from: PathBuf,
    #[arg(positional, default = "out")]
    r#to: PathBuf,
}

fn cli(line: &str) -> Result<Cli, Error> {
    Cli::try_parse(line.split_whitespace())
}

fn serve(line: &str) -> Serve {
    match cli(line).expect("parses").command {
        Command::Serve(serve) => serve,
        other => panic!("expected serve, got {other:?}"),
    }
}

fn help(line: &str) -> String {
    match cli(line) {
        Err(Error::Help { text }) => text,
        other => panic!("expected help, got {other:?}"),
    }
}

#[test]
fn absent_arguments_take_their_defaults() {
    let serve = serve("serve");
    assert_eq!(
        (serve.port, serve.nice_level, serve.quiet),
        (8080, -1, false)
    );
    assert!(serve.allowed.is_empty() && serve.root.is_none());
}

#[test]
fn every_spelling_of_an_option_reads_the_same() {
    for line in [
        "serve --port 80",
        "serve --port=80",
        "serve -p 80",
        "serve -p80",
        "serve -p=80",
    ] {
        assert_eq!(serve(line).port, 80, "{line}");
    }
}

#[test]
fn switches_bundle_and_a_value_may_follow_them() {
    let serve = serve("serve -qp81 -a x --allow y /srv");
    assert!(serve.quiet);
    assert_eq!(serve.port, 81);
    assert_eq!(serve.allowed, ["x", "y"]);
    assert_eq!(serve.root, Some("/srv".into()));
}

#[test]
fn negative_numbers_and_a_lone_dash_are_values() {
    assert_eq!(serve("serve --nice-level -5 -").nice_level, -5);
    assert_eq!(serve("serve -").root, Some("-".into()));
}

#[test]
fn double_dash_ends_the_options() {
    assert_eq!(serve("serve -- --port").root, Some("--port".into()));
}

#[test]
fn parent_options_come_before_the_command() {
    let parsed = cli("-v -c a.toml status").expect("parses");
    assert!(parsed.verbose);
    assert_eq!(parsed.config, Some("a.toml".into()));
    assert_eq!(parsed.command, Command::Status);
    assert_eq!(
        cli("status -v"),
        Err(Error::UnknownOption { name: "-v".into() })
    );
}

#[test]
fn struct_variants_and_nested_commands_parse() {
    let users = cli("add-users ann bo cy").expect("parses").command;
    let rest = vec!["bo".into(), "cy".into()];
    assert_eq!(
        users,
        Command::AddUsers {
            first: "ann".into(),
            rest
        }
    );
    let db = |line| cli(line).expect("parses").command;
    assert_eq!(db("db"), Command::Database(Database { action: None }));
    assert_eq!(
        db("db wipe"),
        Command::Database(Database {
            action: Some(Action::Wipe)
        })
    );
}

#[test]
fn mistakes_are_named() {
    let name = |s: &str| s.to_owned();
    let cases = [
        ("", Error::MissingCommand),
        ("-v", Error::MissingCommand),
        (
            "start",
            Error::UnknownCommand {
                name: name("start"),
            },
        ),
        (
            "--nope status",
            Error::UnknownOption {
                name: name("--nope"),
            },
        ),
        (
            "status extra",
            Error::UnexpectedArgument {
                value: name("extra"),
            },
        ),
        (
            "add-users",
            Error::MissingArgument {
                name: name("<first>"),
            },
        ),
        (
            "serve --port",
            Error::MissingValue {
                name: name("--port"),
            },
        ),
        (
            "serve --port -q",
            Error::MissingValue {
                name: name("--port"),
            },
        ),
        (
            "serve --quiet=1",
            Error::UnexpectedValue {
                name: name("--quiet"),
            },
        ),
        (
            "serve -p1 -p2",
            Error::Repeated {
                name: name("--port"),
            },
        ),
    ];
    for (line, expected) in cases {
        assert_eq!(cli(line), Err(expected), "{line}");
    }
    let error = cli("serve --port=ten").expect_err("not a number");
    assert_eq!(
        error.to_string(),
        "invalid value `ten` for `--port`: invalid digit found in string"
    );
}

#[test]
fn a_user_short_h_replaces_the_help_one() {
    let copy = Copy::try_parse(["-h", "box", "in"]).expect("parses");
    assert_eq!(
        (copy.host.as_str(), copy.from, copy.r#to),
        ("box", "in".into(), "out".into())
    );
    let Err(Error::Help { text }) = Copy::try_parse(["--help"]) else {
        panic!("expected help");
    };
    assert!(
        text.contains("usage: copy --host <host> <from> [to]"),
        "{text}"
    );
    assert!(text.contains("\n      --help"), "{text}");
}

#[test]
fn help_lists_commands_and_options() {
    let expected = "\
Manage a toy server.
Settings come from the command line.

usage: tool [options] <command>

commands:
  serve      Start the server.
  status     Show what runs.
  add-users  Add users.
  db         Work on the database.

options:
  -v, --verbose        Print more.
  -c, --config <file>
  -h, --help           Print this help.
";
    assert_eq!(help("--help"), expected);
    assert_eq!(help("-vh"), expected);
    assert_eq!(Cli::help(), expected);
}

#[test]
fn a_subcommand_has_its_own_help_even_if_arguments_are_missing() {
    assert!(
        help("add-users --help")
            .starts_with("Add users.\n\nusage: tool add-users <first> [rest...]")
    );
    let serve = help("serve -h");
    assert!(
        serve.contains("usage: tool serve [options] [root]"),
        "{serve}"
    );
    assert!(serve.contains("-p, --port <port>"), "{serve}");
    assert!(
        serve.contains("Port to listen on. [default: 8080]"),
        "{serve}"
    );
    assert!(serve.contains("[repeatable]"), "{serve}");
}

#[test]
#[cfg(unix)]
fn paths_need_not_be_unicode() {
    use std::os::unix::ffi::OsStringExt;
    let raw = OsString::from_vec(vec![b'a', 0xff]);
    let option = OsString::from("-hbox");
    let copy = Copy::try_parse([option, raw.clone()]).expect("parses");
    assert_eq!(copy.from, PathBuf::from(&raw));
    let mut joined = OsString::from("--config=");
    joined.push(&raw);
    let parsed = Cli::try_parse([joined, "status".into()]).expect("parses");
    assert_eq!(parsed.config, Some(raw.clone().into()));
    let error = Copy::try_parse([OsString::from("-h"), raw, "x".into()]).expect_err("host");
    assert!(matches!(error, Error::InvalidValue { .. }));
}

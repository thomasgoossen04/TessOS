//! A small to-do tool: options, positionals, subcommands and generated help.

#![allow(clippy::print_stdout)]

use std::path::PathBuf;
use std::str::FromStr;

use g1::cli::{Args, Commands};

/// Keep a list of things to do.
#[derive(Args)]
#[cli(name = "todo")]
struct Cli {
    /// The file holding the list.
    #[arg(short = 'f', default = "todo.txt")]
    file: PathBuf,
    #[command]
    command: Option<Command>,
}

#[derive(Commands)]
enum Command {
    /// Add items to the list.
    Add {
        /// What to do.
        #[arg(positional)]
        item: String,
        #[arg(positional)]
        more: Vec<String>,
        /// low, normal or high.
        #[arg(short = 'p', default = "normal")]
        priority: Priority,
    },
    /// Show the list.
    List(List),
}

#[derive(Args)]
struct List {
    /// Include finished items.
    #[arg(short = 'a')]
    all: bool,
    /// Show at most this many.
    limit: Option<usize>,
}

#[derive(Debug)]
enum Priority {
    Low,
    Normal,
    High,
}

impl FromStr for Priority {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "low" => Ok(Self::Low),
            "normal" => Ok(Self::Normal),
            "high" => Ok(Self::High),
            _ => Err("expected low, normal or high"),
        }
    }
}

fn main() {
    let cli = Cli::parse();
    let file = cli.file.display();
    match cli.command {
        None => print!("{}", Cli::help()),
        Some(Command::Add {
            item,
            more,
            priority,
        }) => {
            for item in std::iter::once(item).chain(more) {
                println!("add to {file} ({priority:?}): {item}");
            }
        }
        Some(Command::List(List { all, limit })) => {
            println!("list {file}: all = {all}, limit = {limit:?}");
        }
    }
}

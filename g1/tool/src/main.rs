//! `g1`: answers questions about g1 with just the part that was asked for, so that AI agents don't
//! read whole source files. See `docs/tool/index.md`.
//!
//! `lex` and `parse` read Rust source, `library` links the crates' items together and `markdown`
//! reads guides and skills. Each command is a module that turns these into text.

mod docs;
mod example;
mod find;
mod lex;
mod library;
mod locate;
mod markdown;
mod output;
mod parse;
#[cfg(test)]
mod repo_tests;
mod search;
mod source;

use std::process::ExitCode;

use g1::cli::{Args, Commands};

use library::Library;
use markdown::Guides;
use output::{Part, page, print};

/// Look up g1's API, guides, examples and source. AI agents: start with `g1 skill`.
#[derive(Args)]
#[cli(name = "g1")]
struct Cli {
    #[command]
    command: Command,
}

#[derive(Commands)]
enum Command {
    /// List the blocks, or show a block (`ui`), an item (`ui::TextField`) or a guide (`ui/controls`).
    Docs {
        #[arg(positional)]
        path: Option<String>,
        /// Start at this line of the answer.
        #[arg(default = 1)]
        from: usize,
        /// Print a long answer whole.
        all: bool,
    },
    /// Find items, guides and skills by words.
    Search {
        #[arg(positional)]
        words: Vec<String>,
    },
    /// Show code that uses an item (`ui::TextField`), or what a block's example does (`ui`).
    Example {
        #[arg(positional)]
        path: String,
        /// Start at this line of the answer.
        #[arg(default = 1)]
        from: usize,
        /// Print a long answer whole.
        all: bool,
    },
    /// Show the source of an item (`ui::TextField::new`), or the outline of a module (`ui::controls`).
    Src {
        #[arg(positional)]
        path: String,
        /// Start at this line of the answer.
        #[arg(default = 1)]
        from: usize,
        /// Print a long answer whole.
        all: bool,
    },
    /// Print the skill to read at the start of a session, or the one of a block or topic.
    Skill {
        #[arg(positional)]
        name: Option<String>,
    },
}

#[expect(clippy::print_stderr)]
fn main() -> ExitCode {
    let command = Cli::parse().command;
    match answer(command) {
        Ok(text) => {
            print(&text);
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{}", problem.trim_end());
            ExitCode::FAILURE
        }
    }
}

fn answer(command: Command) -> Result<String, String> {
    let folder = std::env::current_dir().map_err(|e| format!("no current folder: {e}"))?;
    let checkout = locate::locate(&folder)
        .ok_or("no g1 here: run this in a g1 checkout or in a Cargo project that depends on g1")?;
    let library = Library::open(&checkout.root).map_err(|e| e.to_string())?;
    let guides = Guides::open(&checkout.root).map_err(|e| e.to_string())?;
    match command {
        Command::Docs { path, from, all } => {
            let shown = path.as_deref().unwrap_or("");
            let text = docs::docs(&library, &guides, path.as_deref())
                .ok_or_else(|| missing(&library, &guides, shown))?;
            Ok(page(&text, Part { from, all }, &format!("g1 docs {shown}")))
        }
        Command::Search { words } => {
            let query = words.join(" ");
            search::search(&library, &guides, &query)
                .ok_or_else(|| format!("nothing matches `{query}`; `g1 docs` lists the blocks"))
        }
        Command::Example { path, from, all } => {
            let text = example::example(&library, &path)
                .ok_or_else(|| missing(&library, &guides, &path))?;
            Ok(page(
                &text,
                Part { from, all },
                &format!("g1 example {path}"),
            ))
        }
        Command::Src { path, from, all } => {
            let text =
                source::source(&library, &path).ok_or_else(|| missing(&library, &guides, &path))?;
            Ok(page(&text, Part { from, all }, &format!("g1 src {path}")))
        }
        Command::Skill { name: Some(name) } => match guides.skill(&name) {
            Some(skill) => Ok(format!("{}\n", skill.lines.join("\n"))),
            None => {
                let names: Vec<&str> = guides.skills.iter().map(|s| s.key.as_str()).collect();
                let lines = output::wrap(&names, "  ").join("\n");
                Err(format!("no skill `{name}`; there are:\n{lines}"))
            }
        },
        Command::Skill { name: None } => Ok(session(&library, &checkout)),
    }
}

fn session(library: &Library, checkout: &locate::Checkout) -> String {
    let note = if checkout.fallback {
        let url = "https://github.com/thomasgoossen04/g1.git";
        format!(
            "\nNo project here depends on g1; the answers come from {}. To use it, add\n`g1 = {{ git = \"{url}\", features = [..] }}` to `[dependencies]`.\n",
            checkout.root.display()
        )
    } else {
        String::new()
    };
    let blocks = docs::blocks(library);
    let blocks: String = blocks
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(name, text)| format!("- `{name}`: {}\n", text.trim()))
        .collect();
    let text = include_str!("session.md").replace("{blocks}", &blocks);
    format!("{}\n", text.replace("{note}", &note).trim_end())
}

fn missing(library: &Library, guides: &Guides, path: &str) -> String {
    let sections = docs::sections(guides, path);
    let mut text = format!("nothing in g1 is called `{path}`");
    let near = if sections.is_empty() {
        let keys: Vec<&str> = guides.pages.iter().map(|page| page.key.as_str()).collect();
        find::suggest(library, &keys, path)
    } else {
        sections
    };
    if near.is_empty() {
        text.push_str("; try `g1 search <words>`");
    } else {
        text.push_str(". Did you mean:\n");
        for name in near {
            text.push_str(&format!("  {name}\n"));
        }
    }
    text
}

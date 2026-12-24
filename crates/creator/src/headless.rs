//! The creator in a terminal: it takes what to make from the options, and asks for a release that
//! they don't name when someone is there to answer.

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use g1::http::Client;

use crate::Cli;
use crate::make::{self, Plan, Status};
use crate::net;
use crate::releases::{self, Release};

pub(crate) fn run(cli: &Cli) -> Result<(), String> {
    let client = net::client()?;
    if let Some(folder) = &cli.folder {
        let plan = releases::in_folder(folder, cli.key.as_deref())?;
        return make(&client, &plan, cli);
    }
    if cli.key.is_some() {
        return Err("--key only goes with --folder".into());
    }
    let releases = releases::list(&client)?;
    if cli.list {
        for release in &releases {
            println!("{}\t{}", release.tag, release.date);
        }
        return Ok(());
    }
    if let Some(name) = &cli.release {
        return make(&client, &find(&releases, name)?.plan(&client)?, cli);
    }
    if !std::io::stdin().is_terminal() {
        return Err("say what to make with --release; --list shows what there is".into());
    }
    let result = ask(&releases)
        .and_then(|release| release.plan(&client))
        .and_then(|plan| make(&client, &plan, cli));
    // A window that Windows opened for the program closes with it.
    if cfg!(windows) {
        if let Err(error) = &result {
            eprintln!("error: {error}");
        }
        let _ = line("Press Enter to close.");
    }
    result
}

fn find<'a>(releases: &'a [Release], name: &str) -> Result<&'a Release, String> {
    let found = match name {
        "latest" => releases.iter().find(|release| !release.nightly()),
        tag => releases.iter().find(|release| release.tag == tag),
    };
    found.ok_or_else(|| match name {
        "latest" => "there is no release yet".into(),
        _ => format!("there is no release {name}; --list shows what there is"),
    })
}

fn ask(releases: &[Release]) -> Result<&Release, String> {
    if releases.is_empty() {
        return Err("there is no release yet".into());
    }
    println!("Which TessOS do you want?");
    for (number, release) in releases.iter().enumerate() {
        println!("  {}  {}", number + 1, release.title());
    }
    loop {
        let answer = line("Number [1]: ")?;
        let number = if answer.is_empty() {
            Some(1)
        } else {
            answer.parse::<usize>().ok()
        };
        let chosen = number.and_then(|number| releases.get(number.checked_sub(1)?));
        if let Some(release) = chosen {
            return Ok(release);
        }
    }
}

fn line(question: &str) -> Result<String, String> {
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    match std::io::stdin().lock().read_line(&mut answer) {
        Ok(0) => Err("no answer".into()),
        Ok(_) => Ok(answer.trim().into()),
        Err(e) => Err(e.to_string()),
    }
}

fn make(client: &Client, plan: &Plan, cli: &Cli) -> Result<(), String> {
    let target = cli.output.clone().unwrap_or_else(|| PathBuf::from("."));
    let status = Status::default();
    println!("Making the ISO of {}", plan.version);
    let made = std::thread::scope(|scope| {
        let work = scope.spawn(|| make::make(client, plan, &target, &status));
        let mut shown = String::new();
        while !work.is_finished() {
            show(&status, &mut shown);
            std::thread::sleep(Duration::from_millis(200));
        }
        work.join()
    });
    if std::io::stdout().is_terminal() {
        println!();
    }
    let made = made.map_err(|_| "the ISO creator crashed")??;
    println!("The ISO is ready: {}", made.display());
    Ok(())
}

/// Rewrites one line in a terminal. A log gets a line for every tenth.
fn show(status: &Status, shown: &mut String) {
    let percent = (status.fraction() * 100.0) as u32;
    let what = if status.checking.load(Ordering::Relaxed) {
        "Checking"
    } else {
        "Downloading"
    };
    let terminal = std::io::stdout().is_terminal();
    let percent = if terminal { percent } else { percent / 10 * 10 };
    let line = format!("{what} {percent}%");
    if line == *shown {
        return;
    }
    if terminal {
        print!("\r{line:<20}");
        let _ = std::io::stdout().flush();
    } else {
        println!("{line}");
    }
    *shown = line;
}

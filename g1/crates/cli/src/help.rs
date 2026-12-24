//! Writes the usage line and the help text of a command.

use std::fmt::Write;

use crate::spec::{Arg, Kind, Spec};

pub(crate) fn usage(spec: &Spec, path: &str) -> String {
    let mut out = format!("usage: {path}");
    let options = || spec.args.iter().filter(|a| !a.positional);
    let needed = |a: &&Arg| a.kind == Kind::Required && a.default.is_none();
    if options().any(|a| !needed(&a)) {
        out.push_str(" [options]");
    }
    for arg in options().filter(needed) {
        let _ = write!(out, " --{} <{}>", arg.name, arg.value_name);
    }
    for arg in spec.args.iter().filter(|a| a.positional) {
        let name = arg.value_name;
        let _ = match arg.kind {
            Kind::Repeated => write!(out, " [{name}...]"),
            _ if needed(&arg) => write!(out, " <{name}>"),
            _ => write!(out, " [{name}]"),
        };
    }
    if !spec.subcommands.is_empty() {
        out.push_str(if spec.command_required {
            " <command>"
        } else {
            " [command]"
        });
    }
    out
}

pub(crate) fn help(spec: &Spec, path: &str) -> String {
    let mut out = String::new();
    if !spec.about.is_empty() {
        let _ = writeln!(out, "{}\n", spec.about);
    }
    let _ = writeln!(out, "{}", usage(spec, path));

    let commands = spec.subcommands.iter().map(|sub| {
        let about = if sub.about.is_empty() {
            sub.spec.about
        } else {
            sub.about
        };
        let summary = about.lines().next().unwrap_or_default();
        (sub.name.to_owned(), summary.to_owned())
    });
    section(&mut out, "commands", commands.collect());

    let positionals = spec.args.iter().filter(|a| a.positional);
    let rows = positionals.map(|a| (format!("<{}>", a.value_name), describe(a)));
    section(&mut out, "arguments", rows.collect());

    let taken = |short| spec.args.iter().any(|a| a.short == Some(short));
    let mut rows: Vec<_> = spec
        .args
        .iter()
        .filter(|a| !a.positional)
        .map(|a| (option_names(a), describe(a)))
        .collect();
    if !spec.args.iter().any(|a| !a.positional && a.name == "help") {
        let names = if taken('h') {
            "    --help"
        } else {
            "-h, --help"
        };
        rows.push((names.to_owned(), "Print this help.".to_owned()));
    }
    section(&mut out, "options", rows);
    out
}

fn option_names(arg: &Arg) -> String {
    let mut names = match arg.short {
        Some(short) => format!("-{short}, --{}", arg.name),
        None => format!("    --{}", arg.name),
    };
    if arg.kind != Kind::Switch {
        let _ = write!(names, " <{}>", arg.value_name);
    }
    names
}

fn describe(arg: &Arg) -> String {
    let mut text = arg.help.to_owned();
    let mut note = |note: &str| {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(note);
    };
    if let Some(default) = arg.default {
        note(&format!("[default: {default}]"));
    }
    if arg.kind == Kind::Repeated && !arg.positional {
        note("[repeatable]");
    }
    text
}

fn section(out: &mut String, title: &str, rows: Vec<(String, String)>) {
    if rows.is_empty() {
        return;
    }
    let width = rows
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    let _ = writeln!(out, "\n{title}:");
    for (name, text) in rows {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default();
        let row = format!("  {name:width$}  {first}");
        let _ = writeln!(out, "{}", row.trim_end());
        for line in lines {
            let row = format!("  {:width$}  {line}", "");
            let _ = writeln!(out, "{}", row.trim_end());
        }
    }
}

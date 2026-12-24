//! Writes answers to stdout, a page at a time.

use std::io::Write;

/// The most lines a command prints unless it is asked for all.
const PAGE: usize = 150;

/// Which part of an answer to print.
#[derive(Clone, Copy)]
pub(crate) struct Part {
    /// 1-based.
    pub(crate) from: usize,
    pub(crate) all: bool,
}

/// The chosen part of `text`, and the command for the rest when it is cut off.
pub(crate) fn page(text: &str, part: Part, command: &str) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let start = part.from.saturating_sub(1).min(lines.len());
    let mut end = if part.all {
        lines.len()
    } else {
        (start + PAGE).min(lines.len())
    };
    if lines.len() - end <= 10 {
        end = lines.len();
    }
    let mut out = lines[start..end].join("\n");
    out.push('\n');
    if end < lines.len() {
        let left = lines.len() - end;
        let next = end + 1;
        out.push_str(&format!(
            "\n[{left} more lines: {command} --from {next}, or --all]\n"
        ));
    }
    out
}

/// Prints to stdout; a reader that stops early, such as `head`, is not an error.
pub(crate) fn print(text: &str) {
    let _ = std::io::stdout().write_all(text.as_bytes());
}

/// Joins `names` with commas into lines of at most about 100 characters.
pub(crate) fn wrap(names: &[&str], indent: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = indent.to_string();
    for name in names {
        if line.len() + name.len() > 98 && line.len() > indent.len() {
            lines.push(line.trim_end().to_string());
            line = indent.to_string();
        }
        line.push_str(name);
        line.push_str(", ");
    }
    if line.len() > indent.len() {
        lines.push(line.trim_end().to_string());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_says_how_to_go_on() {
        let text = "x\n".repeat(400);
        let first = page(
            &text,
            Part {
                from: 1,
                all: false,
            },
            "g1 docs ui",
        );
        assert!(first.ends_with("[250 more lines: g1 docs ui --from 151, or --all]\n"));
        let last = page(
            &text,
            Part {
                from: 301,
                all: false,
            },
            "g1 docs ui",
        );
        assert_eq!(last.lines().count(), 100);
        assert_eq!(
            page(&text, Part { from: 1, all: true }, "").lines().count(),
            400
        );
    }

    #[test]
    fn a_few_leftover_lines_are_printed_at_once() {
        let text = "x\n".repeat(155);
        assert_eq!(
            page(
                &text,
                Part {
                    from: 1,
                    all: false
                },
                ""
            )
            .lines()
            .count(),
            155
        );
    }
}

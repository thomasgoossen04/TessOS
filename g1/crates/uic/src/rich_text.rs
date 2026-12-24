//! Rich text display: syntax-highlighted code blocks, markdown, unified diffs, and log viewer.

use crate::tr;
use std::ops::Range;
use std::time::Duration;

use g1_ui::{
    Color, Element, ElementId, Justify, Visual, column, div, label, row, scroll_rows, spacer,
    with_cx,
};

use crate::badge::badge;
use crate::card::separator;
use crate::clipboard;
use crate::theme::{UicTheme, current_theme};
use crate::tokens::Tone;
use crate::typography::{blockquote, heading, inline_code};

const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "for", "while", "loop", "if",
    "else", "match", "return", "use", "mod", "const", "static", "type", "where", "as", "in", "ref",
    "move", "true", "false", "self", "Self", "super", "crate", "import", "module", "return",
];

fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

fn is_type_name(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_uppercase)
}

/// The pieces of a line of code and their colors, in order and without gaps.
fn tokens(line: &str, hash_comments: bool, t: &UicTheme) -> Vec<(Range<usize>, Color)> {
    let p = &t.palette;
    let bytes = line.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let run = |from: usize, belongs: fn(u8) -> bool| {
        let rest = &bytes[from..];
        from + rest.iter().take_while(|&&b| belongs(b)).count()
    };
    while i < bytes.len() {
        let start = i;
        let rest = &line[i..];
        let first = bytes[i];
        let color = if rest.starts_with("//") || (hash_comments && first == b'#') {
            i = bytes.len();
            p.muted
        } else if first == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(bytes.len());
            p.literal
        } else if first == b'@' || (!hash_comments && rest.starts_with("#[")) {
            i = run(i + 1, |b| {
                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'[' | b']')
            });
            p.emphasis
        } else if first.is_ascii_alphabetic() || first == b'_' {
            i = run(i, |b| b.is_ascii_alphanumeric() || b == b'_');
            let word = &line[start..i];
            if is_keyword(word) {
                p.syntax
            } else if is_type_name(word) {
                p.emphasis
            } else {
                p.text
            }
        } else if first.is_ascii_digit() {
            i = run(i, |b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'));
            p.literal
        } else {
            while i < bytes.len() {
                let b = bytes[i];
                if matches!(b, b'"' | b'@' | b'_')
                    || b.is_ascii_alphanumeric()
                    || line[i..].starts_with("//")
                    || (b == b'#' && (hash_comments || line[i..].starts_with("#[")))
                {
                    break;
                }
                i += line[i..].chars().next().map_or(1, char::len_utf8);
            }
            p.text.with_alpha(0.85)
        };
        tokens.push((start..i, color));
    }
    tokens
}

/// A line of code in the colors of `lang`, with `mark` behind the bytes in `marked`.
pub(crate) fn highlight_line(
    line: &str,
    lang: &str,
    marked: &Range<usize>,
    mark: Color,
    t: &UicTheme,
) -> Element {
    let piece = |text: &str| {
        label(text.replace('\t', "    "))
            .text_size(CODE_SIZE)
            .line_height(1.5)
            .nowrap()
            .shrink(0.0)
    };
    let mut r = row().align_center();
    if line.is_empty() {
        return r.child(piece(" "));
    }
    let hash_comments = matches!(lang, "toml" | "bash" | "sh" | "yaml" | "py" | "python");
    for (token, color) in tokens(line, hash_comments, t) {
        let from = marked.start.clamp(token.start, token.end);
        let to = marked.end.clamp(from, token.end);
        for (part, behind) in [
            (token.start..from, Color::TRANSPARENT),
            (from..to, mark),
            (to..token.end, Color::TRANSPARENT),
        ] {
            if !part.is_empty() {
                r = r.child(piece(&line[part]).text_color(color).background(behind));
            }
        }
    }
    r
}

/// Syntax-highlighted Rust code block with line numbers.
pub fn code_block(lines: &[&str]) -> Element {
    code_block_highlighted("code-block", "rust", lines, true)
}

/// Syntax-highlighted code block with a language label, copy button, and optional line numbers.
/// Builds every line: for long files use [`code_view`].
pub fn code_block_highlighted(
    id: &str,
    lang: &str,
    lines: &[&str],
    show_line_numbers: bool,
) -> Element {
    let t = current_theme();
    let mut body = column()
        .padding(12.0)
        .gap(1.0)
        .background(code_background(&t));
    let numbers = show_line_numbers.then(|| number_width(lines.len()));
    for (idx, &line) in lines.iter().enumerate() {
        body = body.child(code_line(idx, line, lang, numbers, &t));
    }
    code_frame(id, lang, lines, body, &t)
}

pub(crate) const CODE_ROW: f32 = 19.0;
pub(crate) const CODE_SIZE: f32 = 12.0;

/// [`code_block_highlighted`] with line numbers for files of any length: `height` logical pixels of
/// code that scroll, of which only the lines that show are built.
pub fn code_view(id: &str, lang: &str, lines: &[&str], height: f32) -> Element {
    let t = current_theme();
    let numbers = Some(number_width(lines.len()));
    let body = scroll_rows(ElementId::new(id).child(3), lines.len(), CODE_ROW, |idx| {
        code_line(idx, lines[idx], lang, numbers, &t)
    })
    .height(height)
    .padding(12.0)
    .background(code_background(&t));
    code_frame(id, lang, lines, body, &t)
}

pub(crate) fn code_background(t: &UicTheme) -> Color {
    t.palette.inset.unwrap_or(t.palette.field)
}

/// Room for the line numbers of `count` lines.
pub(crate) fn number_width(count: usize) -> f32 {
    let digits = count.max(1).ilog10() + 1;
    digits.max(3) as f32 * 8.0
}

fn code_line(idx: usize, line: &str, lang: &str, numbers: Option<f32>, t: &UicTheme) -> Element {
    let mut r = row().align_center().gap(12.0);
    if let Some(width) = numbers {
        r = r.child(
            label(format!("{:>3}", idx + 1))
                .width(width)
                .shrink(0.0)
                .text_size(11.5)
                .text_color(t.palette.muted.with_alpha(0.6))
                .nowrap(),
        );
    }
    r.child(highlight_line(line, lang, &(0..0), Color::TRANSPARENT, t))
}

/// The border, header and copy button around the lines in `body`.
fn code_frame(id: &str, lang: &str, lines: &[&str], body: Element, t: &UicTheme) -> Element {
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let copy_id = base.child(1);
    let copied_key = base.child(2);
    let now = with_cx(|cx| cx.time()).unwrap_or(0.0);
    let mut copied_until = with_cx(|cx| cx.get_state(copied_key, 0.0)).unwrap_or(0.0);

    if with_cx(|cx| cx.is_clicked(copy_id)).unwrap_or(false) {
        clipboard::set(&lines.join("\n"));
        copied_until = now as f32 + 1.5;
        with_cx(|cx| cx.set_state(copied_key, copied_until));
    }
    let copied = (now as f32) < copied_until;
    if copied {
        let left = Duration::from_secs_f32(copied_until - now as f32);
        with_cx(|cx| cx.request_redraw_after(left));
    }

    let header = row()
        .height(32.0)
        .padding_xy(12.0, 0.0)
        .align_center()
        .background(p.surface)
        .child(label(lang).text_size(11.5).text_color(p.muted).medium())
        .child(spacer())
        .child(
            row()
                .id(copy_id)
                .height(22.0)
                .padding_xy(8.0, 0.0)
                .align_center()
                .justify(Justify::Center)
                .rounded(4.0)
                .background(p.field)
                .border(bw, p.line)
                .hover(Visual::background(t.control_fill()))
                .interactive()
                .child(
                    label(if copied { tr!("Copied") } else { tr!("Copy") })
                        .text_size(11.0)
                        .text_color(if copied { p.success } else { p.text })
                        .nowrap(),
                ),
        );

    column()
        .id(base)
        .full_width()
        .font(t.style.mono_font)
        .border(bw, t.panel_border())
        .rounded(t.style.radius)
        .clip()
        .child(header)
        .child(div().full_width().height(bw).background(p.line))
        .child(body)
}

fn render_inline(text: &str, t: &UicTheme) -> Element {
    let p = &t.palette;
    if !text.contains('`') && !text.contains("**") {
        return label(text)
            .text_size(13.5)
            .text_color(p.text)
            .line_height(1.5);
    }
    let mut r = row().gap(2.0).align_center();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            r = r.child(inline_code(&after[..end]));
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            r = r.child(
                label(&after[..end])
                    .text_size(13.5)
                    .text_color(p.text)
                    .medium()
                    .nowrap(),
            );
            rest = &after[end + 2..];
            continue;
        }
        let next_tick = rest.find('`').unwrap_or(rest.len());
        let next_bold = rest.find("**").unwrap_or(rest.len());
        let cut = next_tick.min(next_bold).max(1);
        r = r.child(
            label(&rest[..cut])
                .text_size(13.5)
                .text_color(p.text)
                .nowrap(),
        );
        rest = &rest[cut..];
    }
    r
}

/// Renders basic Markdown lines (headings, fenced code blocks, rules, quotes, bullets, paragraphs).
pub fn markdown(id: &str, lines: &[&str]) -> Element {
    let t = current_theme();
    let mut out = column().id(ElementId::new(id)).gap(8.0);
    let mut i = 0;
    let mut code_idx = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some(lang) = trimmed.strip_prefix("```") {
            let lang = lang.trim();
            let mut block = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                block.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            out = out.child(code_block_highlighted(
                &format!("{id}-code-{code_idx}"),
                if lang.is_empty() { "text" } else { lang },
                &block,
                false,
            ));
            code_idx += 1;
            continue;
        }
        if trimmed == "---" || trimmed == "***" {
            out = out.child(separator());
        } else if let Some(h) = trimmed.strip_prefix("### ") {
            out = out.child(heading(h, 3));
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            out = out.child(heading(h, 2));
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            out = out.child(heading(h, 1));
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            out = out.child(blockquote(q));
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            out = out.child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(label("•").text_size(13.5).text_color(t.palette.accent))
                    .child(render_inline(item, &t)),
            );
        } else {
            out = out.child(render_inline(trimmed, &t));
        }
        i += 1;
    }
    out
}

/// Unified diff viewer tinting `+`, `-`, and `@@` lines. Builds every line: for the diffs of files
/// use [`diff_view`](crate::diff_view).
pub fn diff_viewer(filename: &str, lines: &[&str]) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let mut body = column().background(p.inset.unwrap_or(p.field));
    for &line in lines {
        let (bg, fg) = if line.starts_with("@@") {
            (p.accent.with_alpha(0.14), p.emphasis)
        } else if line.starts_with('+') && !line.starts_with("+++") {
            (p.success.with_alpha(0.14), p.success)
        } else if line.starts_with('-') && !line.starts_with("---") {
            (p.danger.with_alpha(0.14), p.danger)
        } else {
            (Color::TRANSPARENT, p.text)
        };
        body = body.child(
            row()
                .padding_xy(12.0, 2.0)
                .background(bg)
                .child(label(line).text_size(12.0).text_color(fg).line_height(1.45)),
        );
    }
    column()
        .full_width()
        .font(t.style.mono_font)
        .border(bw, t.panel_border())
        .rounded(t.style.radius)
        .clip()
        .child(
            row()
                .height(32.0)
                .padding_xy(12.0, 0.0)
                .align_center()
                .background(p.surface)
                .child(label(filename).text_size(12.0).text_color(p.text).medium()),
        )
        .child(div().full_width().height(bw).background(p.line))
        .child(body)
}

/// Severity-filtered log viewer (`filter_level`: 0 = All, 1 = INFO+, 2 = WARN+, 3 = ERR+).
pub fn log_viewer(
    levels: &[u8],
    timestamps: &[&str],
    messages: &[&str],
    filter_level: u8,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let count = levels.len().min(timestamps.len()).min(messages.len());
    let mut list = column()
        .full_width()
        .background(p.surface)
        .border(bw, t.panel_border())
        .rounded(t.style.radius)
        .clip();
    let mut shown = 0;
    for i in 0..count {
        let lvl = levels[i];
        if lvl < filter_level {
            continue;
        }
        let (tag, tone) = match lvl {
            0 => ("DEBUG", Tone::Neutral),
            1 => ("INFO", Tone::Accent),
            2 => ("WARN", Tone::Warning),
            _ => ("ERR", Tone::Danger),
        };
        if shown > 0 {
            list = list.child(div().full_width().height(bw).background(p.line));
        }
        list = list.child(
            row()
                .padding_xy(12.0, 6.0)
                .gap(10.0)
                .align_center()
                .child(
                    label(timestamps[i])
                        .text_size(11.5)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(badge(tag, tone))
                .child(
                    label(messages[i])
                        .text_size(12.5)
                        .text_color(p.text)
                        .grow(1.0),
                ),
        );
        shown += 1;
    }
    if shown == 0 {
        list = list.child(
            row().padding(16.0).justify(Justify::Center).child(
                label(tr!("No matching log entries"))
                    .text_size(12.5)
                    .text_color(p.muted),
            ),
        );
    }
    list
}

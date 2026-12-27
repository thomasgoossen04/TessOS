//! What changed between two versions of a page, word by word. Paragraphs are matched first, so that a
//! moved sentence or a rewritten paragraph does not scatter over the page. Blank lines don't count.

use std::{fmt::Write, ops::Range};

/// More pairs than this are not compared, so that a huge page does not hold up the window.
const MOST_PAIRS: usize = 16_000_000;
const MOST_PARAGRAPHS: usize = 1_000_000;
/// How much of two paragraphs must be the same to show them as one that changed.
const ALIKE: f32 = 0.5;
/// How many unchanged paragraphs stay in view beside a change.
const AROUND: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Same,
    Removed,
    Added,
}

/// The pieces of one paragraph.
type Paragraph = Vec<(Kind, String)>;

#[derive(Default)]
pub(crate) struct Changes {
    paragraphs: Vec<Paragraph>,
    /// How many words were added and removed.
    pub added: usize,
    pub removed: usize,
}

/// The pairs in order that together score most. A score of 0 is no pair.
fn align(
    a: Range<usize>,
    b: Range<usize>,
    most: usize,
    score: impl Fn(usize, usize) -> f32,
) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n.saturating_mul(m) > most {
        return Vec::new();
    }
    let wide = m + 1;
    let mut best = vec![0f32; (n + 1) * wide];
    let mut paired = vec![false; n * m];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let skip = best[(i + 1) * wide + j].max(best[i * wide + j + 1]);
            let score = score(a.start + i, b.start + j);
            let pair = score + best[(i + 1) * wide + j + 1];
            let take = score > 0. && pair >= skip;
            paired[i * m + j] = take;
            best[i * wide + j] = if take { pair } else { skip };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < n && j < m {
        if paired[i * m + j] {
            pairs.push((a.start + i, b.start + j));
            i += 1;
            j += 1;
        } else if best[(i + 1) * wide + j] >= best[i * wide + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// Pairs what is equal, where `weight` says how much a pair is worth.
fn equal(a: &[&str], b: &[&str], weight: impl Fn(&str) -> f32) -> Vec<(usize, usize)> {
    let start = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (rest_a, rest_b) = (&a[start..], &b[start..]);
    let end = rest_a
        .iter()
        .rev()
        .zip(rest_b.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (to_a, to_b) = (a.len() - end, b.len() - end);
    let mut pairs = (0..start).map(|i| (i, i)).collect::<Vec<_>>();
    pairs.extend(align(start..to_a, start..to_b, MOST_PAIRS, |i, j| {
        if a[i] == b[j] { weight(a[i]) } else { 0. }
    }));
    pairs.extend((0..end).map(|i| (to_a + i, to_b + i)));
    pairs
}

fn is_word(piece: &str) -> bool {
    piece.starts_with(char::is_alphanumeric)
}

/// Words, runs of spaces and single signs.
fn pieces(text: &str) -> Vec<&str> {
    let kind = |c: char| match c {
        c if c.is_alphanumeric() => 0,
        c if c.is_whitespace() => 1,
        _ => 2,
    };
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = rest
            .char_indices()
            .skip(1)
            .find(|&(at, c)| {
                let apostrophe = matches!(c, '\'' | '’')
                    && rest[at + c.len_utf8()..].starts_with(char::is_alphanumeric);
                kind(first) == 2 || kind(c) != kind(first) && !(kind(first) == 0 && apostrophe)
            })
            .map_or(rest.len(), |(at, _)| at);
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

fn compare_words(old: &str, new: &str) -> Paragraph {
    let (a, b) = (pieces(old), pieces(new));
    let pairs = equal(&a, &b, |piece| if is_word(piece) { 1. } else { 0.1 });
    let mut out = Paragraph::new();
    let mut add = |kind: Kind, text: &str| {
        if text.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((last, so_far)) if *last == kind => so_far.push_str(text),
            _ => out.push((kind, text.to_owned())),
        }
    };
    let (mut i, mut j) = (0, 0);
    for run in pairs.chunk_by(|x, y| x.0 + 1 == y.0 && x.1 + 1 == y.1) {
        let (from, to) = (run[0], run[run.len() - 1]);
        let inside = from != (0, 0) && (to.0 + 1, to.1 + 1) != (a.len(), b.len());
        if inside && !run.iter().any(|&(at, _)| is_word(a[at])) {
            continue;
        }
        add(Kind::Removed, &a[i..from.0].concat());
        add(Kind::Added, &b[j..from.1].concat());
        add(Kind::Same, &a[from.0..=to.0].concat());
        (i, j) = (to.0 + 1, to.1 + 1);
    }
    add(Kind::Removed, &a[i..].concat());
    add(Kind::Added, &b[j..].concat());
    out
}

/// How much two sorted lists of words share, from 0 to 1.
fn alike(a: &[&str], b: &[&str]) -> f32 {
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
        }
    }
    2. * shared as f32 / (a.len() + b.len()).max(1) as f32
}

pub(crate) fn compare(old: &str, new: &str) -> Changes {
    fn lines(text: &str) -> Vec<&str> {
        text.lines().filter(|l| !l.trim().is_empty()).collect()
    }
    fn words<'a>(lines: &[&'a str]) -> Vec<Vec<&'a str>> {
        let sorted = |line: &&'a str| {
            let mut words = pieces(line);
            words.retain(|piece| is_word(piece));
            words.sort_unstable();
            words
        };
        lines.iter().map(sorted).collect()
    }
    let (a, b) = (lines(old), lines(new));
    let (words_a, words_b) = (words(&a), words(&b));
    let mut same = equal(&a, &b, |_| 1.);
    same.push((a.len(), b.len()));
    let mut out = Changes::default();
    let (mut i, mut j) = (0, 0);
    for (to_i, to_j) in same {
        let mut changed = align(i..to_i, j..to_j, MOST_PARAGRAPHS, |i, j| {
            let score = alike(&words_a[i], &words_b[j]);
            if score >= ALIKE { score } else { 0. }
        });
        changed.push((to_i, to_j));
        for (at_i, at_j) in changed {
            let whole = |kind: Kind, line: &&str| vec![(kind, (*line).to_owned())];
            out.paragraphs
                .extend(a[i..at_i].iter().map(|line| whole(Kind::Removed, line)));
            out.paragraphs
                .extend(b[j..at_j].iter().map(|line| whole(Kind::Added, line)));
            if at_i < a.len() && at_j < b.len() {
                out.paragraphs.push(compare_words(a[at_i], b[at_j]));
            }
            (i, j) = (at_i + 1, at_j + 1);
        }
    }
    for (kind, text) in out.paragraphs.iter().flatten() {
        let words = pieces(text).into_iter().filter(|p| is_word(p)).count();
        match kind {
            Kind::Added => out.added += words,
            Kind::Removed => out.removed += words,
            Kind::Same => {}
        }
    }
    out
}

impl Changes {
    /// A page that shows the changes with a little around them, styled by `css`.
    pub(crate) fn html(&self, css: &str) -> String {
        let changed = |p: &Paragraph| p.iter().any(|(kind, _)| *kind != Kind::Same);
        let mut shown = vec![false; self.paragraphs.len()];
        for at in (0..shown.len()).filter(|&at| changed(&self.paragraphs[at])) {
            let to = (at + AROUND + 1).min(shown.len());
            shown[at.saturating_sub(AROUND)..to].fill(true);
        }
        let mut out = format!("<!DOCTYPE html><style>{css}</style><body>");
        if !shown.contains(&true) {
            out.push_str("<p class=fold>Only blank lines changed.</p>");
            return out;
        }
        let mut at = 0;
        while at < shown.len() {
            let hidden = shown[at..].iter().take_while(|shown| !**shown).count();
            if hidden > 1 {
                let _ = write!(out, "<p class=fold>{hidden} paragraphs without changes</p>");
                at += hidden;
                continue;
            }
            let paragraph = &self.paragraphs[at];
            out.push_str(if changed(paragraph) {
                "<p class=changed>"
            } else {
                "<p>"
            });
            for (kind, text) in paragraph {
                let text = text
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                let _ = match kind {
                    Kind::Same => write!(out, "{text}"),
                    Kind::Removed => write!(out, "<del>{text}</del>"),
                    Kind::Added => write!(out, "<ins>{text}</ins>"),
                };
            }
            out.push_str("</p>");
            at += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The changes with `[-removed-]` and `{+added+}`, a line for each paragraph.
    fn marked(old: &str, new: &str) -> String {
        let mut out = String::new();
        for paragraph in compare(old, new).paragraphs {
            for (kind, text) in paragraph {
                out += &match kind {
                    Kind::Same => text,
                    Kind::Removed => format!("[-{text}-]"),
                    Kind::Added => format!("{{+{text}+}}"),
                };
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn changes_are_shown_by_word_and_paragraph() {
        for (old, new, expected) in [
            ("", "", ""),
            ("One.", "One.", "One.\n"),
            (
                "Mara didn’t enter the bar.",
                "Mara did enter the old bar.",
                "Mara [-didn’t-]{+did+} enter the{+ old+} bar.\n",
            ),
            (
                "She saw a red fox run by the river.",
                "She saw a blue dog run by the river.",
                "She saw a [-red fox-]{+blue dog+} run by the river.\n",
            ),
            (
                "First.\n\nIt rained all night.\n\nLast.",
                "First.\n\nA new start.\n\nIt rained all day.\n\nLast.",
                "First.\n{+A new start.+}\nIt rained all [-night-]{+day+}.\nLast.\n",
            ),
            (
                "It rained.",
                "Nobody came home.",
                "[-It rained.-]\n{+Nobody came home.+}\n",
            ),
            ("Gone.\nHere.", "Here.", "[-Gone.-]\nHere.\n"),
            ("Same.", "", "[-Same.-]\n"),
        ] {
            assert_eq!(marked(old, new), expected);
        }
    }

    #[test]
    fn both_versions_can_be_read_from_the_changes() {
        let old = "# One\n\n“No,” she said — *twice*.\n  Émile left.\nThe end, & more.";
        let new = "# Two\n\n“Yes,” she said, *once*.\nÉmile’s gone.  \nThe end.\nMore.";
        let changes = compare(old, new);
        for (text, kind) in [(old, Kind::Added), (new, Kind::Removed)] {
            let lines = text.lines().filter(|l| !l.is_empty()).collect::<String>();
            let rebuilt = changes
                .paragraphs
                .iter()
                .flatten()
                .filter(|(of, _)| *of != kind)
                .map(|(_, text)| &**text)
                .collect::<String>();
            assert_eq!(rebuilt, lines);
        }
    }

    #[test]
    fn far_paragraphs_are_folded_and_markup_is_text() {
        let old = (0..9).map(|i| format!("Line {i}.\n\n")).collect::<String>();
        let changes = compare(&old, &old.replace("Line 4.", "Line <b>four</b>."));
        let html = changes.html("");
        assert_eq!(html.matches("3 paragraphs without changes").count(), 2);
        assert!(
            html.contains("&lt;b&gt;") && html.contains("<p>Line 3.</p>"),
            "{html}"
        );
        assert!(
            compare("One\nTwo", "One\n\nTwo")
                .html("")
                .contains("Only blank lines")
        );
    }

    #[test]
    fn a_long_rewritten_chapter_is_compared_soon() {
        let text = |word: &str| {
            (0..400)
                .map(|i| {
                    format!("{word} {i} went to {word} and saw {} of them. ", i * 7).repeat(5)
                        + "\n\n"
                })
                .collect::<String>()
        };
        let start = std::time::Instant::now();
        let changes = compare(&text("Mara"), &text("Someone"));
        assert!(changes.added >= 4000 && changes.removed >= 4000);
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }
}

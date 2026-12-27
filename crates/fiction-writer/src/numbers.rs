//! Chapter numbers in the names of pages, and the order that pages are read in.

use crate::series::page_parts;

const SMALL: [&str; 20] = [
    "Zero",
    "One",
    "Two",
    "Three",
    "Four",
    "Five",
    "Six",
    "Seven",
    "Eight",
    "Nine",
    "Ten",
    "Eleven",
    "Twelve",
    "Thirteen",
    "Fourteen",
    "Fifteen",
    "Sixteen",
    "Seventeen",
    "Eighteen",
    "Nineteen",
];
const TENS: [&str; 8] = [
    "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety",
];

/// A number in English words, such as `Twenty-One`. One of a thousand or more stays in digits.
fn spell(number: u32) -> String {
    match number {
        0..20 => SMALL[number as usize].into(),
        20..100 => {
            let tens = TENS[number as usize / 10 - 2];
            match number % 10 {
                0 => tens.into(),
                rest => format!("{tens}-{}", spell(rest)),
            }
        }
        100..1000 => {
            let hundreds = format!("{} Hundred", spell(number / 100));
            match number % 100 {
                0 => hundreds,
                rest => format!("{hundreds} and {}", spell(rest)),
            }
        }
        _ => number.to_string(),
    }
}

fn find(list: &[&str], word: &str) -> Option<u32> {
    let at = list.iter().position(|w| w.eq_ignore_ascii_case(word))?;
    u32::try_from(at).ok()
}

/// The number below a hundred that `words` start with, and how many of them it takes.
fn below_hundred(words: &[&str]) -> Option<(u32, usize)> {
    let first = words.first()?;
    if let Some(number) = find(&SMALL, first) {
        return Some((number, 1));
    }
    let tens = (find(&TENS, first)? + 2) * 10;
    match words.get(1).and_then(|word| find(&SMALL, word)) {
        Some(rest @ 1..10) => Some((tens + rest, 2)),
        _ => Some((tens, 1)),
    }
}

/// The number that `words` start with, and how many of them it takes.
fn spelled(words: &[&str]) -> Option<(u32, usize)> {
    let (number, used) = below_hundred(words)?;
    let is = |at: usize, word: &str| words.get(at).is_some_and(|w| w.eq_ignore_ascii_case(word));
    if !(1..10).contains(&number) || !is(used, "hundred") {
        return Some((number, used));
    }
    let used = used + 1;
    let and = usize::from(is(used, "and"));
    Some(match below_hundred(&words[used + and..]) {
        Some((rest, more)) => (number * 100 + rest, used + and + more),
        None => (number * 100, used),
    })
}

/// The number in digits that a title starts with, and where it ends.
fn leading(title: &str) -> Option<(u32, usize)> {
    let end = title
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(title.len());
    if title[end..].starts_with(char::is_alphabetic) {
        return None;
    }
    Some((title[..end].parse().ok()?, end))
}

/// Whether a title starts with a number in digits.
pub(crate) fn is_numbered(title: &str) -> bool {
    leading(title).is_some()
}

/// The chapter that a title names: `01 - Rain`, `Chapter 1`, `Chapter One: Rain` or `Twenty-One`.
pub(crate) fn number(title: &str) -> Option<u32> {
    if let Some((number, _)) = leading(title) {
        return Some(number);
    }
    let words = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    if words.first()?.eq_ignore_ascii_case("chapter") {
        let words = &words[1..];
        return match words.first()?.parse() {
            Ok(number) => Some(number),
            Err(_) => spelled(words).map(|(number, _)| number),
        };
    }
    spelled(&words)
        .filter(|(_, used)| *used == words.len())
        .map(|(number, _)| number)
}

/// The title with a number of two digits or more in front: its own, or else `next`.
pub(crate) fn numbered(title: &str, next: u32) -> String {
    match leading(title) {
        Some((number, end)) => format!("{number:02}{}", &title[end..]),
        None => format!("{:02} - {title}", number(title).unwrap_or(next)),
    }
}

/// The number after the highest chapter of `story`.
pub(crate) fn next_chapter<'a>(keys: impl Iterator<Item = &'a String>, story: &str) -> u32 {
    keys.filter_map(|key| page_parts(key))
        .filter(|(mode, of, _)| *mode == 0 && *of == story)
        .filter_map(|(_, _, title)| number(title))
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}

/// The name a chapter gets when the owner gives it none, such as `02 - Chapter Two`.
pub(crate) fn suggestion(next: u32) -> String {
    numbered(&format!("Chapter {}", spell(next)), next)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    /// Its length without zeros in front, and its digits, which sorts numbers of any size.
    Number(usize, String),
    Text(String),
}

/// What pages are sorted by. Numbers in titles count as numbers, so 2 comes before 10.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Order {
    folder: String,
    unnumbered: bool,
    chapter: u32,
    title: Vec<Part>,
    /// Tells `1` from `01`.
    key: String,
}

/// Where a page comes in its folder. Chapters and plans are read by the chapter they name, and the ones
/// without a number come last.
pub(crate) fn order(key: &str) -> Order {
    let (folder, file) = key.rsplit_once('/').unwrap_or(("", key));
    let chapter = match page_parts(key) {
        Some((0 | 3, _, title)) => number(title),
        _ => None,
    };
    let mut title = Vec::new();
    let mut rest = file.strip_suffix(".md").unwrap_or(file);
    while let Some(first) = rest.chars().next() {
        let digits = first.is_ascii_digit();
        let end = rest
            .find(|c: char| c.is_ascii_digit() != digits)
            .unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        rest = after;
        title.push(if digits {
            let part = part.trim_start_matches('0');
            Part::Number(part.len(), part.to_owned())
        } else {
            Part::Text(part.to_lowercase())
        });
    }
    Order {
        folder: folder.to_owned(),
        unnumbered: chapter.is_none(),
        chapter: chapter.unwrap_or(0),
        title,
        key: key.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapters_are_numbered_in_words_and_digits() {
        for (title, is) in [
            ("01 - Rain", Some(1)),
            ("7", Some(7)),
            ("Chapter 12", Some(12)),
            ("chapter ten", Some(10)),
            ("Chapter One: The Bar", Some(1)),
            ("Chapter Twenty-One", Some(21)),
            ("Chapter Forty two", Some(42)),
            ("Chapter One Hundred and Five", Some(105)),
            ("Chapter Two Hundred", Some(200)),
            ("Nineteen", Some(19)),
            ("One Night", None),
            ("3rd Shift", None),
            ("Chapter", None),
            ("Chapter of Accidents", None),
            ("Épilogue", None),
            ("", None),
        ] {
            assert_eq!(number(title), is, "{title}");
        }
        for n in 0..1000 {
            assert_eq!(number(&format!("Chapter {}", spell(n))), Some(n));
        }
    }

    #[test]
    fn a_number_goes_in_front_once() {
        for (title, is) in [
            ("Chapter One", "01 - Chapter One"),
            ("The Bar", "12 - The Bar"),
            ("3 - The Bar", "03 - The Bar"),
            ("01 - Chapter One", "01 - Chapter One"),
            ("Chapter 104", "104 - Chapter 104"),
        ] {
            assert_eq!(numbered(title, 12), is);
        }
        assert_eq!(suggestion(2), "02 - Chapter Two");
    }

    #[test]
    fn a_new_chapter_gets_the_next_number_of_its_story() {
        let pages = [
            "Stories/One/Chapters/01 Rain.md",
            "Stories/One/Chapters/Chapter Ten.md",
            "Stories/One/Plans/40.md",
            "World/12.md",
        ]
        .map(str::to_owned);
        assert_eq!(next_chapter(pages.iter(), "One"), 11);
        assert_eq!(next_chapter(pages.iter(), "Two"), 1);
    }

    #[test]
    fn pages_are_in_reading_order() {
        let sorted = |folder: &str, titles: &[&str]| {
            let wanted = titles
                .iter()
                .map(|title| format!("{folder}/{title}.md"))
                .collect::<Vec<_>>();
            let mut keys = wanted.clone();
            keys.sort();
            keys.sort_by_cached_key(|key| order(key));
            assert_eq!(keys, wanted);
        };
        sorted(
            "Stories/A/Chapters",
            &[
                "Chapter One",
                "2 - Two",
                "Chapter Three",
                "Chapter Four",
                "10 - Ten",
                "Chapter Eleven",
                "100",
                "Epilogue",
            ],
        );
        sorted("World", &["Deck 2", "Deck 10", "The Ark", "two moons"]);
    }
}

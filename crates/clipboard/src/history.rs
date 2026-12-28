//! What was copied, the latest first. It is only ever in memory, so it ends with the session.

use g1::ipc::Message;
use g1::ui::Image;
use g1::uic::tr;
use std::sync::Arc;

/// The most entries kept.
const MOST: usize = 100;
/// The most bytes all entries have together.
const LARGEST: usize = 128 << 20;
/// How much of a text is searched, in characters. All entries have to fit in one message.
const SEARCHED: usize = 32 << 10;
/// How much of a text the list shows.
const SHOWN: usize = 240;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Kind {
    Text,
    /// Addresses of files, one on each line.
    Files,
    /// A small copy to show and the size of the picture itself, when they could be made.
    Picture(Option<Image>, Option<(u32, u32)>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    /// Never used for another entry.
    pub(crate) id: u64,
    pub(crate) kind: Kind,
    /// The type it is offered to programs as.
    pub(crate) mime: String,
    pub(crate) bytes: Arc<[u8]>,
    /// What the list shows of it.
    pub(crate) preview: String,
    /// The start of it in lower case, for searching.
    text: Arc<str>,
}

/// An entry without its content, for the process that shows the history.
#[derive(Debug, Message)]
pub(crate) struct Item {
    id: u64,
    /// 0 for text, 1 for files and 2 for a picture.
    kind: u8,
    preview: String,
    text: String,
}

/// The width, height and RGBA pixels of a small copy.
pub(crate) type Thumb = (u32, u32, Vec<u8>);

#[derive(Default)]
pub(crate) struct History {
    entries: Vec<Entry>,
    next: u64,
}

impl History {
    /// Puts something copied on top. Copied again, it moves there.
    pub(crate) fn add(&mut self, kind: Kind, mime: &str, bytes: Vec<u8>) {
        if bytes.is_empty() || bytes.len() > LARGEST {
            return;
        }
        let same = |e: &Entry| e.mime == mime && *e.bytes == *bytes;
        if let Some(at) = self.entries.iter().position(same) {
            let entry = self.entries.remove(at);
            self.entries.insert(0, entry);
            return;
        }
        let (preview, text) = match &kind {
            Kind::Text => {
                let text = String::from_utf8_lossy(&bytes);
                if text.trim().is_empty() {
                    return;
                }
                let start: String = text.chars().take(SEARCHED).collect();
                (shown(&text), start.to_lowercase())
            }
            Kind::Files => {
                let names = names(&String::from_utf8_lossy(&bytes));
                let shown = shown(&names.join("\n"));
                (shown, names.join("\n").to_lowercase())
            }
            Kind::Picture(_, size) => (
                size.map_or_else(
                    || tr!("Picture"),
                    |(w, h)| tr!("Picture, {w} × {h}", w = w, h = h),
                ),
                "picture image".into(),
            ),
        };
        self.next += 1;
        self.entries.insert(
            0,
            Entry {
                id: self.next,
                kind,
                mime: mime.into(),
                bytes: bytes.into(),
                preview,
                text: text.into(),
            },
        );
        self.entries.truncate(MOST);
        let mut total = 0;
        self.entries.retain(|e| {
            total += e.bytes.len();
            total <= LARGEST
        });
    }

    /// The entries that have every word of `query`.
    pub(crate) fn find(&self, query: &str) -> Vec<Entry> {
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        self.entries
            .iter()
            .filter(|e| words.iter().all(|w| e.text.contains(w)))
            .cloned()
            .collect()
    }

    pub(crate) fn get(&self, id: u64) -> Option<Entry> {
        self.entries.iter().find(|e| e.id == id).cloned()
    }

    pub(crate) fn items(&self) -> Vec<Item> {
        let item = |e: &Entry| Item {
            id: e.id,
            kind: match e.kind {
                Kind::Text => 0,
                Kind::Files => 1,
                Kind::Picture(..) => 2,
            },
            preview: e.preview.clone(),
            text: e.text.to_string(),
        };
        self.entries.iter().map(item).collect()
    }

    pub(crate) fn thumb(&self, id: u64) -> Option<Thumb> {
        match self.get(id)?.kind {
            Kind::Picture(Some(small), _) => {
                Some((small.width(), small.height(), small.pixels().to_vec()))
            }
            _ => None,
        }
    }

    /// The history as [`History::items`] gives it, whose entries have no content.
    pub(crate) fn shown(items: Vec<Item>, thumb: impl Fn(u64) -> Option<Thumb>) -> History {
        let entry = |item: Item| Entry {
            kind: match item.kind {
                0 => Kind::Text,
                1 => Kind::Files,
                _ => {
                    let small = thumb(item.id);
                    Kind::Picture(small.map(|(w, h, p)| Image::from_rgba(w, h, p)), None)
                }
            },
            id: item.id,
            mime: String::new(),
            bytes: Arc::default(),
            preview: item.preview,
            text: item.text.into(),
        };
        History {
            entries: items.into_iter().map(entry).collect(),
            next: 0,
        }
    }

    pub(crate) fn remove(&mut self, id: u64) {
        self.entries.retain(|e| e.id != id);
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The first lines that say something, without the indentation they share.
fn shown(text: &str) -> String {
    // Looking at the start is enough, however long the text is.
    let start: String = text
        .trim_start_matches(['\n', '\r'])
        .chars()
        .take(2000)
        .collect();
    let lines: Vec<&str> = start
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .collect();
    let indent = |l: &&str| l.len() - l.trim_start().len();
    let shared = lines.iter().map(indent).min().unwrap_or(0);
    let lines: Vec<&str> = lines
        .iter()
        .map(|l| l.get(shared..).unwrap_or(l).trim_end())
        .collect();
    let text = lines.join("\n").replace('\t', "    ");
    text.chars().take(SHOWN).collect()
}

/// The names of the files in a `text/uri-list`.
fn names(list: &str) -> Vec<String> {
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|uri| {
            let name = uri.trim_end_matches('/').rsplit('/').next().unwrap_or(uri);
            decode(name)
        })
        .collect()
}

/// Turns `%20` and its like back into what they stand for.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = text
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn samples() -> History {
    let mut history = History::default();
    let pixels = (0..80u32)
        .flat_map(|y| (0..160u32).flat_map(move |x| [x as u8, (y * 3) as u8, 160, 255]))
        .collect();
    let picture = Image::from_rgba(160, 80, pixels);
    let text = |history: &mut History, text: &str| {
        history.add(Kind::Text, "text/plain;charset=utf-8", text.into());
    };
    text(&mut history, "https://wiki.archlinux.org/title/Btrfs");
    text(
        &mut history,
        "    fn main() {\n        println!(\"Hello\");\n    }\n",
    );
    history.add(
        Kind::Files,
        "text/uri-list",
        b"file:///home/alex/Holiday%20plan.odt\r\nfile:///home/alex/map.pdf\r\n".to_vec(),
    );
    history.add(
        Kind::Picture(Some(picture), Some((1920, 960))),
        "image/png",
        vec![1],
    );
    text(&mut history, "Meet at the station at half past nine");
    history
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(history: &mut History, text: &str) {
        history.add(Kind::Text, "text/plain", text.into());
    }

    fn previews(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.preview.as_str()).collect()
    }

    #[test]
    fn the_latest_is_first_and_nothing_is_there_twice() {
        let mut history = History::default();
        for text in ["one", "two", "", " \n", "one"] {
            add(&mut history, text);
        }
        let all = history.find("");
        assert_eq!(previews(&all), ["one", "two"]);
        history.remove(all[0].id);
        assert_eq!(previews(&history.find("")), ["two"]);
    }

    #[test]
    fn old_and_large_entries_make_room() {
        let mut history = History::default();
        for i in 0..MOST + 5 {
            add(&mut history, &format!("entry {i}"));
        }
        assert_eq!(history.find("").len(), MOST);
        assert!(
            history
                .find("entry 4")
                .iter()
                .all(|e| e.preview != "entry 4")
        );
        let picture = |byte: u8| vec![byte; LARGEST / 2 + 1];
        history.add(Kind::Picture(None, None), "image/png", picture(1));
        history.add(Kind::Picture(None, None), "image/png", picture(2));
        assert_eq!(history.find("").len(), 1);
    }

    #[test]
    fn the_list_and_small_copies_go_to_the_other_process() {
        let history = samples();
        let bytes = history.items().to_bytes();
        let items = Vec::<Item>::from_bytes(&bytes).expect("items");
        let shown = History::shown(items, |id| history.thumb(id));
        assert_eq!(previews(&shown.find("")), previews(&history.find("")));
        let picture = &shown.find("picture")[0];
        let Kind::Picture(Some(small), _) = &picture.kind else {
            panic!("no small copy");
        };
        assert_eq!((small.width(), small.height()), (160, 80));
        assert!(picture.bytes.is_empty());
        assert_eq!(
            history.get(picture.id).map(|e| e.mime).as_deref(),
            Some("image/png")
        );
    }

    #[test]
    fn a_full_history_fits_in_one_message() {
        // The largest lower case text: three bytes for each character.
        let mut history = History::default();
        for i in 0..MOST {
            add(&mut history, &format!("{i}{}", "€".repeat(SEARCHED)));
        }
        assert!(history.items().to_bytes().len() < g1::ipc::MAX_MESSAGE_BYTES);
    }

    #[test]
    fn every_word_is_searched_for() {
        let history = samples();
        assert_eq!(history.find("STATION nine").len(), 1);
        assert_eq!(history.find("holiday plan").len(), 1);
        assert_eq!(history.find("picture").len(), 1);
        assert!(history.find("station ten").is_empty());
    }

    #[test]
    fn previews_are_short() {
        assert_eq!(
            shown("\n\n    a {\n\n        b\n    }\n    c"),
            "a {\n    b\n}"
        );
        assert_eq!(shown(&"x".repeat(9000)).len(), SHOWN);
        assert_eq!(
            names("# x\r\nfile:///a/b%20c\r\nfile:///d/%C3%BC/\r\n"),
            ["b c", "ü"]
        );
        assert_eq!(decode("100%"), "100%");
    }
}

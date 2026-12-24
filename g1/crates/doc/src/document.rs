//! `Document`: a page read into its tree, style sheets and images, with everything it refers to
//! asked for once, up front.

use std::path::{Path, PathBuf};

use g1_core::{HashMap, parallel_map};

use crate::css::Sheet;
use crate::css::value::{self, join};
use crate::html::entities::windows_1252;
use crate::html::{Dom, Kind, NodeId, parse};
use crate::image::{Picture, Pictures};
use crate::style::Sheets;
use crate::svg::image_address;
use crate::{Error, markdown, style};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    Stylesheet,
    Image,
}

/// Something a page refers to, by its address as the page gives it, with the page's `<base>` and
/// the address of the style sheet it is in applied.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Resource {
    pub kind: ResourceKind,
    pub url: String,
}

/// A page, ready to be shown by a `DocumentView`. It can be read on another thread.
pub struct Document {
    pub(crate) dom: Dom,
    pub(crate) sheets: Sheets,
    pub(crate) pictures: Pictures,
    title: String,
    missing: Vec<Resource>,
}

type Load<'a> = dyn FnMut(&Resource) -> Option<Vec<u8>> + 'a;

const LARGEST_FILE: u64 = 1 << 28;

impl Document {
    /// Reads HTML. Images and style sheets in `data:` addresses are part of it; the ones it
    /// refers to are left out and listed by `missing`.
    pub fn html(source: &str) -> Document {
        Document::html_with(source, &mut |_| None)
    }

    /// Reads HTML and calls `load` for every image and style sheet it refers to. What `load`
    /// returns `None` for is left out.
    pub fn html_with(source: &str, load: &mut dyn FnMut(&Resource) -> Option<Vec<u8>>) -> Document {
        let dom = parse(source);
        let mut loader = Loader {
            base: base_of(&dom),
            load,
            missing: Vec::new(),
        };
        let author = loader.sheets(&dom);
        let pictures = loader.pictures(&dom, &author);
        Document {
            title: title_of(&dom),
            sheets: Sheets::page(author, dom.quirks, loader.base),
            missing: loader.missing,
            dom,
            pictures,
        }
    }

    /// Reads an HTML file, or Markdown when its name ends in `.md` or `.markdown`, with the images
    /// and style sheets next to it: those the page gives a relative address. Nothing is loaded from the network or from an absolute path.
    pub fn open(path: impl AsRef<Path>) -> Result<Document, Error> {
        Document::open_inner(path.as_ref())
    }

    fn open_inner(path: &Path) -> Result<Document, Error> {
        let mut source = decode_text(&std::fs::read(path)?);
        let is_markdown = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
        if is_markdown {
            source = markdown(&source);
        }
        let folder = path.parent().unwrap_or(Path::new("")).to_owned();
        Ok(Document::html_with(&source, &mut |resource| {
            let path = local_path(&folder, &resource.url)?;
            // A device or a pipe could keep the program waiting.
            let info = std::fs::metadata(&path).ok()?;
            if !info.is_file() || info.len() > LARGEST_FILE {
                return None;
            }
            std::fs::read(path).ok()
        }))
    }

    /// The page's title, empty when it has none.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// What the page refers to and doesn't show, because it was not loaded or can't be read.
    pub fn missing(&self) -> &[Resource] {
        &self.missing
    }
}

/// The file a relative address names, seen from `folder`.
fn local_path(folder: &Path, url: &str) -> Option<PathBuf> {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    let name = String::from_utf8(percent_decode(&url[..end])).ok()?;
    let absolute = name.starts_with(['/', '\\']) || name.contains([':', '\0']);
    (!absolute && !name.is_empty()).then(|| folder.join(name))
}

/// The text of a file: UTF-8, UTF-16 with a byte order mark, or else windows-1252.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&b| read(b)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => bytes.iter().map(|&b| windows_1252(b)).collect(),
        },
    }
}

fn title_of(dom: &Dom) -> String {
    let title = (0..dom.nodes.len() as NodeId).find(|&id| dom.tag(id) == "title");
    let text = title.map(|id| dom.text(id)).unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn base_of(dom: &Dom) -> String {
    let mut elements = (0..dom.nodes.len() as NodeId).filter_map(|id| dom.element(id));
    let base = elements.find(|e| e.tag == "base" && e.attribute("href").is_some());
    base.and_then(|e| e.attribute("href"))
        .unwrap_or("")
        .trim()
        .to_owned()
}

struct Loader<'a> {
    base: String,
    load: &'a mut Load<'a>,
    missing: Vec<Resource>,
}

impl Loader<'_> {
    fn get(&mut self, kind: ResourceKind, url: String) -> Option<Vec<u8>> {
        if let Some(data) = data_url(&url) {
            return Some(data);
        }
        let resource = Resource { kind, url };
        let found = (self.load)(&resource);
        if found.is_none() {
            self.miss(resource);
        }
        found
    }

    fn miss(&mut self, resource: Resource) {
        if !self.missing.contains(&resource) {
            self.missing.push(resource);
        }
    }

    fn sheets(&mut self, dom: &Dom) -> Sheet {
        let mut sheet = Sheet::default();
        for id in 0..dom.nodes.len() as NodeId {
            let Some(element) = dom.element(id) else {
                continue;
            };
            let media = element.attribute("media").unwrap_or("");
            match element.tag.as_str() {
                "style" => {
                    let base = self.base.clone();
                    self.add_sheet(&mut sheet, &dom.text(id), media, &base);
                }
                "link" => {
                    let rel = element.attribute("rel").unwrap_or("").to_ascii_lowercase();
                    let mut words = rel.split_ascii_whitespace();
                    let applies = words.clone().any(|w| w == "stylesheet")
                        && !words.any(|w| w == "alternate");
                    let href = element.attribute("href").map(str::trim);
                    let Some(href) = href.filter(|h| applies && !h.is_empty()) else {
                        continue;
                    };
                    let url = join(&self.base, href);
                    if let Some(bytes) = self.get(ResourceKind::Stylesheet, url.clone()) {
                        self.add_sheet(&mut sheet, &decode_text(&bytes), media, &url);
                    }
                }
                _ => {}
            }
        }
        sheet
    }

    fn add_sheet(&mut self, sheet: &mut Sheet, source: &str, media: &str, base: &str) {
        let wrapped;
        let source = if media.is_empty() {
            source
        } else {
            wrapped = format!("@media {media} {{ {source} }}");
            &wrapped
        };
        let mut seen: Vec<String> = Vec::new();
        sheet.add(source, base, &mut |url| {
            if seen.iter().any(|s| s == url) {
                return None;
            }
            seen.push(url.to_owned());
            let bytes = self.get(ResourceKind::Stylesheet, url.to_owned())?;
            Some(decode_text(&bytes))
        });
    }

    fn pictures(&mut self, dom: &Dom, author: &Sheet) -> Pictures {
        let mut files: Vec<(Resource, Vec<u8>)> = Vec::new();
        let mut known: HashMap<String, Option<usize>> = HashMap::default();
        let mut shown: Vec<(NodeId, usize)> = Vec::new();
        let mut file = |loader: &mut Loader, url: String| {
            *known.entry(url.clone()).or_insert_with(|| {
                let kind = ResourceKind::Image;
                let bytes = loader.get(kind, url.clone())?;
                files.push((Resource { kind, url }, bytes));
                Some(files.len() - 1)
            })
        };
        for id in 0..dom.nodes.len() as NodeId {
            let Some(url) = image_url(dom, id).or_else(|| image_address(dom, id)) else {
                continue;
            };
            let url = join(&self.base, &url);
            if let Some(index) = file(self, url) {
                shown.push((id, index));
            }
        }
        for url in style::background_addresses(dom, author, &self.base) {
            file(self, url);
        }
        let decoded = parallel_map(&files, |(_, bytes)| Picture::read(bytes).ok());
        let mut out = Pictures::default();
        let mut places = Vec::new();
        for (picture, (mut resource, _)) in decoded.into_iter().zip(files) {
            places.push(picture.is_some().then_some(out.list.len()));
            match picture {
                Some(picture) => {
                    out.addresses.insert(resource.url, out.list.len());
                    out.list.push(picture);
                }
                None => {
                    if resource.url.starts_with("data:") {
                        let end = resource.url.find(',').unwrap_or(resource.url.len());
                        resource.url.truncate(end);
                    }
                    self.miss(resource);
                }
            }
        }
        let shown = shown.into_iter();
        out.shown = shown
            .filter_map(|(id, file)| Some((id, places[file]?)))
            .collect();
        out
    }
}

fn image_url(dom: &Dom, id: NodeId) -> Option<String> {
    let Kind::Element(element) = &dom.node(id).kind else {
        return None;
    };
    if element.tag != "img" {
        return None;
    }
    let set = || {
        let set = element.attribute("srcset")?;
        set.split_whitespace()
            .next()
            .map(|u| u.trim_end_matches(','))
    };
    let source = element.attribute("src").map(str::trim);
    let url = source.filter(|s| !s.is_empty()).or_else(set)?;
    Some(value::url(url))
}

/// The bytes in a `data:` address.
pub(crate) fn data_url(url: &str) -> Option<Vec<u8>> {
    let start = url.get(..5)?;
    if !start.eq_ignore_ascii_case("data:") {
        return None;
    }
    let (kind, data) = url[5..].split_once(',')?;
    let bytes = percent_decode(data);
    if kind.to_ascii_lowercase().ends_with(";base64") {
        return Some(base64_decode(&bytes));
    }
    Some(bytes)
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let digit = |at: usize| {
        let c = char::from(*bytes.get(at)?);
        c.to_digit(16).map(|d| d as u8)
    };
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (digit(at + 1), digit(at + 2))
        {
            out.push(high << 4 | low);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    out
}

fn base64_decode(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for &c in text {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_addresses() {
        for (base, url, joined) in [
            ("", "a.css", "a.css"),
            ("css/site.css", "b.css", "css/b.css"),
            ("css/site.css", "../b.css", "css/../b.css"),
            ("https://x.org/a/b.html", "c.png", "https://x.org/a/c.png"),
            ("https://x.org/a/b.html", "/c.png", "https://x.org/c.png"),
            ("https://x.org", "c.png", "https://x.org/c.png"),
            ("https://x.org/a/", "http://y.org/d", "http://y.org/d"),
            ("a/b", "//y.org/d", "//y.org/d"),
        ] {
            assert_eq!(join(base, url), joined);
        }
    }

    #[test]
    fn only_relative_addresses_are_local() {
        let folder = Path::new("site");
        let path = |url| local_path(folder, url);
        assert_eq!(path("img/a%20b.png?v=1"), Some(folder.join("img/a b.png")));
        for url in [
            "/etc/passwd",
            "%2Fetc/passwd",
            "file:///x",
            "http://x/y",
            "//host/x",
            "\\\\host\\x",
            "C:x",
            "",
        ] {
            assert_eq!(path(url), None, "{url}");
        }
    }

    #[test]
    fn reads_data_addresses() {
        assert_eq!(
            data_url("data:text/plain;base64,aGVsbG8="),
            Some(b"hello".to_vec())
        );
        assert_eq!(data_url("data:,a%20b"), Some(b"a b".to_vec()));
        assert_eq!(data_url("a.png"), None);
        assert_eq!(data_url("dé"), None);
    }

    #[test]
    fn reads_text_in_old_encodings() {
        assert_eq!(decode_text("é".as_bytes()), "é");
        assert_eq!(decode_text(b"caf\xe9 \x93x\x94"), "café “x”");
        assert_eq!(decode_text(&[0xff, 0xfe, b'a', 0]), "a");
    }

    #[test]
    fn asks_for_what_the_page_refers_to() {
        let mut asked = Vec::new();
        let page = "<base href='site/'><link rel=stylesheet href=a.css><img src=b.png>\
                    <img src=b.png><style>@import 'c.css';</style><title> A \n page </title>";
        let document = Document::html_with(page, &mut |r| {
            asked.push(r.url.clone());
            r.url
                .ends_with("a.css")
                .then(|| b"@import 'sub/d.css';".to_vec())
        });
        assert_eq!(
            asked,
            ["site/a.css", "site/sub/d.css", "site/c.css", "site/b.png"]
        );
        assert_eq!(document.missing().len(), 3);
        assert_eq!(document.title(), "A page");
    }

    #[test]
    fn asks_for_the_backgrounds_that_are_used() {
        let mut asked = Vec::new();
        let page = "<link rel=stylesheet href=css/a.css><p class=a style='background:url(b.png)'>\
                    <table background=c.png><svg><image href=d.png /></svg>";
        Document::html_with(page, &mut |r| {
            asked.push(r.url.clone());
            let sheet = ".a { background-image: url(x.png), url('../y.png') } \
                         .unused { background: url(z.png) } p { fill: url(#g); --v: url(v.png) }";
            r.url.ends_with("css").then(|| sheet.into())
        });
        assert_eq!(asked[..2], ["css/a.css", "d.png"]);
        asked[2..].sort();
        let expected = ["b.png", "c.png", "css/../y.png", "css/v.png", "css/x.png"];
        assert_eq!(asked[2..], expected);
    }
}

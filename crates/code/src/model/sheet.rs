//! Drawings on a flat sheet: an SVG file that can also hold views of 3D models, with labels and
//! measurements that know where the parts of those are. `make` puts plain SVG in their place and paints it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use g1::ui::Image;
use tess_code_executor::protocol::Still;

use super::making::{Busy, Step};
use super::sketch::lines::Lines;
use super::sketch::{self, Style};
use super::{blender, png, still};
use tess_preview::model::scene;

/// The longest side, in pixels, of a draft, of a final picture and of any.
const DRAFT: f32 = 1600.0;
const FINAL: f32 = 3200.0;
const MOST: f32 = 4096.0;
/// The largest drawing that is read, and a picture in it.
pub(crate) const LARGEST: u64 = 8 << 20;
const LARGEST_PICTURE: u64 = 64 << 20;
const MOST_VIEWS: usize = 12;
/// How many views are kept, so that a change of the text around them is quick.
const KEPT: usize = 24;

/// What of SVG isn't painted, and what to tell about it.
const UNKNOWN: [&str; 9] = [
    "filter",
    "textpath",
    "foreignobject",
    "animate",
    "animatetransform",
    "script",
    "video",
    "iframe",
    "feturbulence",
];
/// The elements that SVG doesn't have.
const OWN: [&str; 5] = ["model", "label", "measure", "scalebar", "paper"];
/// Attributes of those that go on to what they draw.
const LOOKS: [&str; 20] = [
    "id",
    "class",
    "style",
    "color",
    "opacity",
    "fill",
    "fill-opacity",
    "stroke",
    "stroke-width",
    "stroke-opacity",
    "stroke-dasharray",
    "stroke-linecap",
    "stroke-linejoin",
    "font-size",
    "font-family",
    "font-weight",
    "font-style",
    "letter-spacing",
    "mask",
    "clip-path",
];

pub(crate) struct Sheet {
    pub image: Image,
    /// What the agent needs to know to go on.
    pub about: String,
}

/// An element as the file has it.
#[derive(Debug, PartialEq)]
struct Tag {
    /// From its `<` to the end of its closing tag, when it is one of `OWN`.
    range: Range<usize>,
    /// The end of its opening tag.
    open: usize,
    name: String,
    attributes: Vec<(String, String)>,
    content: String,
}

impl Tag {
    fn get(&self, name: &str) -> Option<&str> {
        let mut all = self.attributes.iter();
        all.find(|(n, _)| n == name).map(|(_, v)| v.trim())
    }

    fn text(&self, name: &str) -> &str {
        self.get(name).unwrap_or_default()
    }

    fn number(&self, name: &str) -> Result<Option<f32>, String> {
        let Some(text) = self.get(name) else {
            return Ok(None);
        };
        let number = text.strip_suffix("px").unwrap_or(text).parse::<f32>();
        match number {
            Ok(number) if number.is_finite() => Ok(Some(number)),
            _ => Err(format!(
                "`{name}` of <{}> is a number, not {text}.",
                self.name
            )),
        }
    }

    fn needed(&self, name: &str) -> Result<f32, String> {
        self.number(name)?
            .ok_or_else(|| format!("<{}> needs `{name}`.", self.name))
    }

    /// Refuses what it doesn't know, which is likely a mistake.
    fn allow(&self, own: &[&str]) -> Result<(), String> {
        let known = |name: &str| own.contains(&name) || LOOKS.contains(&name);
        match self.attributes.iter().find(|(name, _)| !known(name)) {
            None => Ok(()),
            Some((name, _)) => Err(format!(
                "<{}> has no `{name}`. It takes {}, and attributes for its look such as stroke and font-size.",
                self.name,
                own.join(", ")
            )),
        }
    }

    /// The attributes for its look, for the group that takes its place.
    fn looks(&self, except: &[&str]) -> String {
        let mut out = String::new();
        for (name, value) in &self.attributes {
            if LOOKS.contains(&&**name) && !except.contains(&&**name) {
                write!(out, " {name}=\"{}\"", escape(value)).ok();
            }
        }
        out
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// The elements of an SVG file, without comments and what else isn't drawn.
fn tags(source: &str) -> Result<Vec<Tag>, String> {
    let mut found: Vec<Tag> = Vec::new();
    let mut at = 0;
    while let Some(start) = source[at..].find('<').map(|i| at + i) {
        let rest = &source[start..];
        let line = || source[..start].matches('\n').count() + 1;
        let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
            .into_iter()
            .find(|(open, _)| rest.starts_with(open));
        if let Some((_, close)) = skipped {
            let end = rest.find(close);
            at = start
                + end.ok_or_else(|| format!("line {}: {close} is missing.", line()))?
                + close.len();
            continue;
        }
        let word = &rest[1..];
        let name: String = word
            .chars()
            .take_while(|c| !c.is_whitespace() && !matches!(c, '>' | '/'))
            .collect();
        if name.is_empty() || name.starts_with('!') {
            // An end, or the document type.
            at = start + rest.find('>').map_or(rest.len(), |end| end + 1);
            continue;
        }
        let mut left = &word[name.len()..];
        let mut attributes = Vec::new();
        let closed = loop {
            left = left.trim_start();
            if let Some(after) = left.strip_prefix("/>") {
                left = after;
                break true;
            }
            if let Some(after) = left.strip_prefix('>') {
                left = after;
                break false;
            }
            let end = left.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/'));
            let broken = || format!("line {}: the tag <{name} isn't right.", line());
            let end = end.filter(|end| *end > 0).ok_or_else(broken)?;
            let key = left[..end].to_lowercase();
            left = left[end..].trim_start();
            let value = left
                .strip_prefix('=')
                .map(str::trim_start)
                .ok_or_else(broken)?;
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
            let quote = quote.ok_or_else(broken)?;
            let (value, after) = value[1..].split_once(quote).ok_or_else(broken)?;
            attributes.push((key, unescape(value)));
            left = after;
        };
        let open = source.len() - left.len();
        let name = name.to_lowercase();
        let (mut end, mut content) = (open, String::new());
        if !closed && OWN.contains(&&*name) {
            let close = format!("</{name}>");
            let to = left
                .find(&close)
                .ok_or_else(|| format!("line {}: {close} is missing.", line()))?;
            content = left[..to].to_owned();
            end = open + to + close.len();
        }
        found.push(Tag {
            range: start..end,
            open,
            name,
            attributes,
            content,
        });
        at = end;
    }
    Ok(found)
}

/// A part of a model in the picture of a view, in its pixels.
#[derive(Debug, Clone, Default)]
pub(super) struct Place {
    /// Left, top, right and bottom.
    pub area: [f32; 4],
    /// A place where it shows.
    pub spot: Option<[f32; 2]>,
}

/// A view of a model as Blender showed it.
struct Seen {
    size: (f32, f32),
    /// The meters in a pixel; 0 with perspective.
    finest: f32,
    places: BTreeMap<String, Place>,
    drawn: Drawn,
}

enum Drawn {
    /// Lines in pixels, each with how much it stands out, and the address of a picture of the shape.
    Lines(Vec<(f32, Vec<[f32; 2]>)>, String),
    /// The addresses of the picture and of the shape that is cut out of it, unless it has paper of its own.
    Picture(String, Option<String>),
}

static SEEN: Mutex<Vec<(String, Arc<Seen>)>> = Mutex::new(Vec::new());

/// A view in its place on the sheet.
struct View<'a> {
    tag: &'a Tag,
    /// Left, top, width and height of the room it has.
    room: [f32; 4],
    seen: Arc<Seen>,
    /// How much of the sheet a pixel of it takes.
    by: f32,
}

impl View<'_> {
    fn corner(&self) -> [f32; 2] {
        let [x, y, w, h] = self.room;
        let (wide, high) = self.seen.size;
        [
            x + (w - wide * self.by) / 2.0,
            y + (h - high * self.by) / 2.0,
        ]
    }

    fn at(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [left, top] = self.corner();
        [left + x * self.by, top + y * self.by]
    }

    /// What a meter takes on the sheet.
    fn meter(&self) -> f32 {
        self.by / self.seen.finest
    }

    fn place(&self, part: &str) -> Result<&Place, String> {
        let places = &self.seen.places;
        if let Some(place) = places.get(part) {
            return Ok(place);
        }
        let low = part.to_lowercase();
        let same: Vec<&String> = places
            .keys()
            .filter(|name| name.rsplit('/').next().unwrap_or(name).to_lowercase() == low)
            .collect();
        if let [only] = same.as_slice() {
            return Ok(&places[*only]);
        }
        let like = places.keys().filter(|name| {
            let name = name.to_lowercase();
            !name.is_empty() && (name.contains(&low) || low.contains(&name))
        });
        let like: Vec<&str> = like.take(12).map(String::as_str).collect();
        Err(format!(
            "There is no part {part} in {}. {}",
            self.tag.text("src"),
            if like.is_empty() {
                "model_info lists the parts.".to_owned()
            } else {
                format!("It has {}.", like.join(", "))
            }
        ))
    }
}

/// Makes the picture of the drawing `source`. `find` gives the file that it names, if it may be used.
pub(crate) fn make(
    source: &str,
    still: &Still,
    find: &dyn Fn(&str) -> Result<PathBuf, String>,
    busy: &Busy,
    is_stopped: &(dyn Fn() -> bool + Sync),
) -> Result<Sheet, String> {
    let all = tags(source)?;
    let root = all
        .iter()
        .find(|tag| tag.name == "svg")
        .ok_or("It has no <svg>.")?;
    let frame = frame(root)?;
    let [_, _, width, height] = frame;
    let longest = match (still.width.max(still.height), still.quality == "final") {
        (0, true) => FINAL,
        (0, false) => DRAFT,
        (side, _) => side as f32,
    };
    let fine = (longest.min(MOST) / width.max(height)).max(1e-6);
    let size = [width, height].map(|side| (side * fine).round().max(1.0) as u32);
    let text = match root.number("font-size")? {
        Some(size) if size > 0.0 => size,
        _ => width.max(height) / 80.0,
    };
    // Thinner than this and a line is lost in a book.
    let line = width.max(height) / 1400.0;

    let mut about = String::new();
    let missing: Vec<&str> = UNKNOWN
        .into_iter()
        .filter(|name| all.iter().any(|tag| tag.name == *name))
        .collect();
    if !missing.is_empty() {
        writeln!(
            about,
            "Not drawn, since it isn't known here: {}.",
            missing.join(", ")
        )
        .ok();
    }
    let views = views(&all, still, fine, find, busy, is_stopped)?;
    for view in &views {
        let [x, y] = view.corner();
        let (w, h) = (view.seen.size.0 * view.by, view.seen.size.1 * view.by);
        write!(
            about,
            "{} is drawn from {x:.0}, {y:.0} to {:.0}, {:.0}",
            name_of(view.tag),
            x + w,
            y + h
        )
        .ok();
        if view.seen.finest > 0.0 {
            write!(about, ", and a meter is {:.4}", view.meter()).ok();
        }
        let [.., wide, high] = view.room;
        if w > wide * 1.02 || h > high * 1.02 {
            write!(
                about,
                ". It is larger than its room of {wide:.0} × {high:.0}"
            )
            .ok();
        }
        about += ".\n";
    }
    let off: Vec<&str> = all
        .iter()
        .filter(|tag| tag.name == "label" && runs_off(tag, &views, frame, text))
        .map(|tag| tag.content.trim())
        .collect();
    if !off.is_empty() {
        writeln!(
            about,
            "These labels likely run off the sheet, since text goes on away from its part: {}.",
            off.join(", ")
        )
        .ok();
    }
    busy.step(Step::Drawing);

    let mut out = String::with_capacity(source.len() * 2);
    let mut at = 0;
    let mut problems = Vec::new();
    for tag in &all {
        let by_id = |attribute: &str| -> Result<&View, String> {
            let id = tag.text(attribute);
            match views.as_slice() {
                [only] if id.is_empty() => Ok(only),
                _ => views
                    .iter()
                    .find(|v| !id.is_empty() && v.tag.text("id") == id)
                    .ok_or_else(|| {
                        format!(
                            "<{}> needs `{attribute}` with the id of a <model>.",
                            tag.name
                        )
                    }),
            }
        };
        let (range, made) = match &*tag.name {
            "svg" if tag.range == root.range => (tag.range.clone(), Ok(opening(root, frame, size))),
            "model" => {
                let view = views.iter().find(|view| std::ptr::eq(view.tag, tag));
                let made = view.ok_or_else(|| "A view is missing.".to_owned());
                (tag.range.clone(), made.map(|view| placed(view, line)))
            }
            "label" => (
                tag.range.clone(),
                by_id("of").and_then(|view| label(tag, view, text, line)),
            ),
            "measure" => (
                tag.range.clone(),
                by_id("of").and_then(|view| measure(tag, view, text, line)),
            ),
            "scalebar" => (
                tag.range.clone(),
                by_id("of").and_then(|view| scale_bar(tag, view, text, line)),
            ),
            "paper" => (tag.range.clone(), paper(tag, frame, size, still.seed)),
            "image" => match picture(tag, find) {
                Ok(None) => continue,
                made => (
                    tag.range.start..tag.open,
                    made.map(Option::unwrap_or_default),
                ),
            },
            _ => continue,
        };
        out += &source[at..range.start];
        at = range.end;
        match made {
            Ok(made) => out += &made,
            Err(problem) => problems.push(problem),
        }
    }
    out += &source[at..];
    if !problems.is_empty() {
        problems.dedup();
        return Err(problems.join("\n"));
    }
    if is_stopped() {
        return Err(blender::STOPPED.into());
    }
    let image = g1::doc::decode_image(out.as_bytes())
        .map_err(|e| format!("The drawing can't be painted: {e}"))?;
    Ok(Sheet {
        image: on_white(&image),
        about,
    })
}

fn name_of(tag: &Tag) -> String {
    match tag.text("id") {
        "" => format!("The view of {}", tag.text("src")),
        id => format!("The view {id}"),
    }
}

/// What the sheet shows of its own space.
fn frame(root: &Tag) -> Result<[f32; 4], String> {
    let numbers = root
        .text("viewbox")
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|n| !n.is_empty())
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()
        .unwrap_or_default();
    let frame = match numbers.as_slice() {
        &[x, y, w, h] => [x, y, w, h],
        _ => match (root.number("width"), root.number("height")) {
            (Ok(Some(w)), Ok(Some(h))) => [0.0, 0.0, w, h],
            _ => return Err("Give <svg> a viewBox, such as viewBox=\"0 0 1600 1100\".".into()),
        },
    };
    let [.., w, h] = frame;
    let fits = frame.iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0;
    if fits && w / h < 8.0 && h / w < 8.0 {
        Ok(frame)
    } else {
        Err(
            "The viewBox of <svg> has sides above 0, of which one is less than 8 times the other."
                .into(),
        )
    }
}

/// The opening tag of the sheet at the size of its picture.
fn opening(root: &Tag, [x, y, w, h]: [f32; 4], size: [u32; 2]) -> String {
    let mut out = format!(
        "<svg width=\"{}\" height=\"{}\" viewBox=\"{x} {y} {w} {h}\"",
        size[0], size[1]
    );
    for (name, value) in &root.attributes {
        if !["width", "height", "viewbox"].contains(&&**name) {
            write!(out, " {name}=\"{}\"", escape(value)).ok();
        }
    }
    out + ">"
}

fn on_white(image: &Image) -> Image {
    let mut pixels = image.pixels().to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for value in &mut pixel[..3] {
            *value = ((u32::from(*value) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    Image::from_rgba(image.width(), image.height(), pixels)
}

fn address(kind: &str, bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = format!("data:image/{kind};base64,");
    out.reserve(bytes.len() * 4 / 3 + 4);
    for group in bytes.chunks(3) {
        let bits = (0..3).fold(0, |bits, i| {
            bits << 8 | u32::from(group.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            out.push(if i > group.len() {
                '='
            } else {
                char::from(SIGNS[(bits >> (18 - 6 * i) & 63) as usize])
            });
        }
    }
    out
}

/// An `<image>` with the picture it names inside it, or nothing when it has one.
fn picture(
    tag: &Tag,
    find: &dyn Fn(&str) -> Result<PathBuf, String>,
) -> Result<Option<String>, String> {
    let href = tag
        .get("href")
        .or(tag.get("xlink:href"))
        .unwrap_or_default();
    if href.starts_with("data:") {
        return Ok(None);
    }
    let path = find(href)?;
    let end = scene::extension(&path);
    let kind = match &*end {
        "jpg" | "jpeg" => "jpeg",
        "png" | "gif" | "bmp" => &end,
        _ => return Err(format!("{href} isn't a PNG, JPEG, GIF or BMP file.")),
    };
    let size = path.metadata().map_or(u64::MAX, |info| info.len());
    if size > LARGEST_PICTURE {
        return Err(format!("{href} is too large or can't be read."));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("{href} can't be read: {e}"))?;
    let mut out = format!("<image href=\"{}\"", address(kind, &bytes));
    for (name, value) in &tag.attributes {
        if !name.ends_with("href") {
            write!(out, " {name}=\"{}\"", escape(value)).ok();
        }
    }
    Ok(Some(out + "/>"))
}

/// Looks at every model of the sheet, and gives each view its size.
fn views<'a>(
    all: &'a [Tag],
    still: &Still,
    fine: f32,
    find: &dyn Fn(&str) -> Result<PathBuf, String>,
    busy: &Busy,
    is_stopped: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<View<'a>>, String> {
    let models: Vec<&Tag> = all.iter().filter(|tag| tag.name == "model").collect();
    if models.len() > MOST_VIEWS {
        return Err(format!(
            "A drawing has at most {MOST_VIEWS} views of models."
        ));
    }
    let mut asked = Vec::new();
    for tag in models {
        asked.push((tag, look(tag, still, fine, find)?));
    }
    let mut views = Vec::new();
    for (tag, (room, look)) in asked {
        let seen = look.take(busy, is_stopped)?;
        let [.., w, h] = room;
        let by = (w / seen.size.0).min(h / seen.size.1);
        views.push(View {
            tag,
            room,
            seen,
            by,
        });
    }
    let shared = |view: &View| view.tag.text("scale") == "shared";
    let least = views.iter().filter(|view| shared(view)).map(View::meter);
    let least = least.fold(f32::INFINITY, f32::min);
    for view in &mut views {
        let scale = if shared(view) {
            Some(least)
        } else {
            view.tag.number("scale").map_err(|_| {
                "`scale` is what a meter takes on the sheet, or `shared` for one scale that suits all views with it."
            })?
        };
        if let Some(scale) = scale {
            if view.seen.finest == 0.0 {
                return Err(
                    "A view with perspective has no `scale`. Leave out `lens`, or `scale`.".into(),
                );
            }
            if scale <= 0.0 {
                return Err("`scale` is above 0.".into());
            }
            view.by = scale * view.seen.finest;
        }
    }
    Ok(views)
}

/// What is asked of Blender for a view.
struct Look {
    model: PathBuf,
    draw: Draw,
    about: still::About,
}

/// How a view is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Draw {
    /// As lines of the sheet.
    Lines,
    /// As a picture on it.
    As(Style),
}

impl Draw {
    fn is_flat(self) -> bool {
        matches!(self, Draw::Lines | Draw::As(Style::Silhouette))
    }
}

fn look(
    tag: &Tag,
    still: &Still,
    fine: f32,
    find: &dyn Fn(&str) -> Result<PathBuf, String>,
) -> Result<([f32; 4], Look), String> {
    tag.allow(&[
        "src", "x", "y", "width", "height", "from", "part", "draw", "scale", "lens", "lights",
        "roll", "cut", "hide",
    ])?;
    let model = find(tag.text("src"))?;
    if scene::extension(&model) != "blend" {
        return Err(format!("{} isn't a .blend file.", tag.text("src")));
    }
    let room = [
        tag.number("x")?.unwrap_or(0.0),
        tag.number("y")?.unwrap_or(0.0),
        tag.needed("width")?,
        tag.needed("height")?,
    ];
    let [.., w, h] = room;
    if w <= 0.0 || h <= 0.0 {
        return Err("<model> has a width and a height above 0.".into());
    }
    let draw = tag.get("draw").unwrap_or("lines");
    let draw = Style::ALL
        .into_iter()
        .find(|(name, _)| *name == draw)
        .map(|(_, style)| Draw::As(style))
        .or((draw == "lines").then_some(Draw::Lines))
        .ok_or_else(|| {
            format!("`draw` is lines, render, ink, pencil, wash or silhouette, not {draw}.")
        })?;
    // Lines are found in a picture, and get finer with it.
    let pixels = fine * w.max(h);
    let pixels = if draw.is_flat() {
        (pixels * 3.0).clamp(1800.0, 3600.0)
    } else {
        pixels.clamp(300.0, 3600.0)
    };
    let finer = pixels / w.max(h);
    let mut of = Still {
        from: tag.get("from").unwrap_or("front").into(),
        quality: still.quality.clone(),
        seed: still.seed,
        ..Still::default()
    };
    for name in ["part", "lights", "roll", "lens"] {
        of.set(name, tag.text(name))?;
    }
    of.flat = of.lens == 0.0;
    (of.width, of.height) = (
        ((w * finer).round() as u32).max(64),
        ((h * finer).round() as u32).max(64),
    );
    let cut = tag.number("cut")?.unwrap_or(0.0);
    if !(0.0..1.0).contains(&cut) || cut > 0.0 && !of.flat {
        return Err("`cut` is from 0 to 1, how deep a view without `lens` is cut open.".into());
    }
    let hide = tag.text("hide").split(',').map(str::trim);
    let hide = hide
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    let about = still::About {
        still: of,
        cut,
        hide,
        is_view: true,
    };
    Ok((room, Look { model, draw, about }))
}

impl Look {
    /// Shows the model, unless the same was seen before.
    fn take(
        &self,
        busy: &Busy,
        is_stopped: &(dyn Fn() -> bool + Sync),
    ) -> Result<Arc<Seen>, String> {
        let key = format!(
            "{:?} {:?} {:?} {:?}",
            self.model,
            super::stamp(&self.model),
            self.draw,
            self.about
        );
        let kept = || SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        {
            let mut all = kept();
            if let Some(at) = all.iter().position(|(k, _)| *k == key) {
                let found = all.remove(at);
                let seen = found.1.clone();
                all.push(found);
                return Ok(seen);
            }
        }
        busy.step(Step::Preparing);
        let shown = still::show(
            &self.model,
            &self.about,
            (!self.draw.is_flat(), true),
            None,
            busy,
            is_stopped,
        )?;
        busy.step(Step::Drawing);
        let shape = &shown.shape;
        let mask = || {
            let pixels = shape.ids.iter().flat_map(|id| {
                let value = if *id == 0 { 0 } else { 255 };
                [value, value, value, 255]
            });
            let pixels: Vec<u8> = pixels.collect();
            address("png", &png::encode(shape.width, shape.height, &pixels))
        };
        let jpeg = |image: &Image| {
            let bytes = g1::doc::encode_jpeg(image, 95).ok_or("The view is too large.")?;
            Ok::<_, String>(address("jpeg", &bytes))
        };
        let drawn = match self.draw {
            Draw::Lines => Drawn::Lines(smooth(&sketch::lines_of(shape)), mask()),
            Draw::As(Style::Silhouette) => Drawn::Lines(Vec::new(), mask()),
            Draw::As(Style::Render) => {
                let pixels: Vec<u8> = shape
                    .light
                    .iter()
                    .flat_map(|[r, g, b, _]| [*r, *g, *b, 255])
                    .collect();
                Drawn::Picture(
                    jpeg(&Image::from_rgba(
                        shape.width as u32,
                        shape.height as u32,
                        pixels,
                    ))?,
                    Some(mask()),
                )
            }
            Draw::As(style) => Drawn::Picture(
                jpeg(&sketch::draw(shape, style, self.about.still.seed))?,
                None,
            ),
        };
        let seen = Arc::new(Seen {
            size: (shape.width as f32, shape.height as f32),
            finest: shape.finest,
            places: shown.places,
            drawn,
        });
        let mut all = kept();
        if all.len() >= KEPT {
            all.remove(0);
        }
        all.push((key, seen.clone()));
        Ok(seen)
    }
}

/// Lines in pixels without their steps, and with few points.
fn smooth(lines: &Lines) -> Vec<(f32, Vec<[f32; 2]>)> {
    let paths = lines.paths.iter().filter(|path| path.at.len() >= 6);
    let paths = paths.map(|path| {
        let mut at: Vec<[f32; 2]> = path
            .at
            .iter()
            .map(|(x, y)| [*x as f32 + 0.5, *y as f32 + 0.5])
            .collect();
        for _ in 0..3 {
            let was = at.clone();
            for i in 1..at.len() - 1 {
                at[i] = [0, 1].map(|c| (was[i - 1][c] + 2.0 * was[i][c] + was[i + 1][c]) / 4.0);
            }
        }
        (path.level, thinned(&at, 0.6))
    });
    paths.collect()
}

/// The points that a line needs to stay within `most` of what it was.
fn thinned(line: &[[f32; 2]], most: f32) -> Vec<[f32; 2]> {
    let mut keep = vec![false; line.len()];
    let mut left = vec![(0, line.len() - 1)];
    while let Some((from, to)) = left.pop() {
        (keep[from], keep[to]) = (true, true);
        let (a, b) = (line[from], line[to]);
        let (along, up) = (b[0] - a[0], b[1] - a[1]);
        let length = along.hypot(up);
        let away = |p: [f32; 2]| {
            let (x, y) = (p[0] - a[0], p[1] - a[1]);
            if length < 1e-3 {
                x.hypot(y)
            } else {
                (x * up - y * along).abs() / length
            }
        };
        let furthest = (from + 1..to).max_by(|i, j| away(line[*i]).total_cmp(&away(line[*j])));
        if let Some(at) = furthest.filter(|at| away(line[*at]) > most) {
            left.extend([(from, at), (at, to)]);
        }
    }
    let kept = line.iter().zip(keep).filter(|(_, keep)| *keep);
    kept.map(|(p, _)| *p).collect()
}

/// A view as SVG.
fn placed(view: &View, line: f32) -> String {
    let [x, y] = view.corner();
    let (w, h) = (view.seen.size.0 * view.by, view.seen.size.1 * view.by);
    let area =
        format!("x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" preserveAspectRatio=\"none\"");
    let cut = |mask: &str| -> (String, String) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (
            format!(
                "<mask id=\"tess-shape-{id}\" maskContentUnits=\"userSpaceOnUse\"><image {area} href=\"{mask}\"/></mask>"
            ),
            format!("mask=\"url(#tess-shape-{id})\""),
        )
    };
    let looks = view.tag.looks(&["fill", "stroke", "stroke-width"]);
    let mut out = format!("<g{looks}>");
    match &view.seen.drawn {
        Drawn::Picture(picture, mask) => {
            let (defined, used) = mask.as_deref().map(cut).unwrap_or_default();
            write!(out, "{defined}<image {area} href=\"{picture}\" {used}/>").ok();
        }
        Drawn::Lines(lines, mask) => {
            let filled = view
                .tag
                .get("fill")
                .or(lines.is_empty().then_some("currentColor"));
            if let Some(fill) = filled.filter(|fill| *fill != "none") {
                let (defined, used) = cut(mask);
                let fill = escape(fill);
                write!(out, "{defined}<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"{fill}\" stroke=\"none\" {used}/>").ok();
            }
            let wide = view
                .tag
                .number("stroke-width")
                .ok()
                .flatten()
                .unwrap_or(line);
            let stroke = escape(view.tag.get("stroke").unwrap_or("currentColor"));
            write!(
                out,
                "<g fill=\"none\" stroke=\"{stroke}\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            )
            .ok();
            // A tenth of a pixel is enough, whatever the units of the sheet are.
            let digits = (1.0 - view.by.log10()).ceil().clamp(0.0, 7.0) as usize;
            for (class, share, levels) in [
                ("seam", 0.55, 0.0..1.9),
                ("edge", 1.0, 1.9..2.9),
                ("outline", 1.7, 2.9..f32::INFINITY),
            ] {
                let mut path = String::new();
                for (_, line) in lines.iter().filter(|(level, _)| levels.contains(level)) {
                    for (i, point) in line.iter().enumerate() {
                        let [x, y] = view.at(*point);
                        let step = if i == 0 { 'M' } else { 'L' };
                        write!(path, "{step}{x:.digits$} {y:.digits$}").ok();
                    }
                }
                if !path.is_empty() {
                    write!(
                        out,
                        "<path class=\"{class}\" stroke-width=\"{}\" d=\"{path}\"/>",
                        wide * share
                    )
                    .ok();
                }
            }
            out += "</g>";
        }
    }
    out + "</g>"
}

/// Two numbers from 0 to 1, across and down.
fn share(tag: &Tag, name: &str) -> Result<Option<[f32; 2]>, String> {
    let Some(text) = tag.get(name) else {
        return Ok(None);
    };
    let numbers = text.split([',', ' ']).filter(|n| !n.is_empty());
    let numbers: Vec<f32> = numbers.filter_map(|n| n.parse().ok()).collect();
    match numbers.as_slice() {
        &[x, y] if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => Ok(Some([x, y])),
        _ => Err(format!(
            "`{name}` is a place in the part from 0 to 1, across and down, such as 0.5,0."
        )),
    }
}

/// The size of the text of an element, which is what its looks say or what suits the sheet.
fn text_size(tag: &Tag, usual: f32) -> Result<f32, String> {
    Ok(tag
        .number("font-size")?
        .filter(|size| *size > 0.0)
        .unwrap_or(usual))
}

/// The group that an element becomes, and the group of its text.
fn group(tag: &Tag, line: f32) -> String {
    format!(
        "<g{} fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\">",
        tag.looks(&["fill", "stroke", "stroke-width", "font-size"]),
        escape(tag.get("stroke").unwrap_or("currentColor")),
        tag.number("stroke-width")
            .ok()
            .flatten()
            .unwrap_or(line * 0.8)
    )
}

fn ink(tag: &Tag) -> String {
    format!(
        "fill=\"{}\" stroke=\"none\"",
        escape(
            tag.get("fill")
                .or(tag.get("stroke"))
                .unwrap_or("currentColor")
        )
    )
}

/// Whether the text of a label is wider than the sheet there, going by letters of a usual width.
fn runs_off(tag: &Tag, views: &[View], [left, _, wide, _]: [f32; 4], size: f32) -> bool {
    let view = match views {
        [only] => Some(only),
        _ => views.iter().find(|v| v.tag.text("id") == tag.text("of")),
    };
    let place = view.and_then(|view| Some((view, view.place(tag.text("part")).ok()?)));
    let (Some((view, place)), Ok(Some(x)), Ok(size)) =
        (place, tag.number("x"), text_size(tag, size))
    else {
        return false;
    };
    let [from, _, to, _] = place.area;
    let to_x = match share(tag, "at") {
        Ok(Some([x, _])) => from + (to - from) * x,
        _ => place.spot.map_or((from + to) / 2.0, |spot| spot[0]),
    };
    let to_x = view.at([to_x, 0.0])[0];
    let letters = tag
        .content
        .trim()
        .lines()
        .map(|line| line.trim().chars().count());
    let long = letters.max().unwrap_or(0) as f32 * size * 0.5;
    let (from, to) = if (to_x - x).abs() < size * 1.5 {
        (x - long / 2.0, x + long / 2.0)
    } else if to_x < x {
        (x, x + long)
    } else {
        (x - long, x)
    };
    from < left || to > left + wide
}

/// Text at a place, with a line from it to a part.
fn label(tag: &Tag, view: &View, size: f32, line: f32) -> Result<String, String> {
    tag.allow(&["of", "part", "at", "x", "y"])?;
    let part = tag.text("part");
    let about = |e: String| format!("The label “{}”: {e}", tag.content.trim());
    let place = view.place(part).map_err(about)?;
    let [left, top, right, bottom] = place.area;
    let to = match share(tag, "at")? {
        Some([x, y]) => [left + (right - left) * x, top + (bottom - top) * y],
        None => place.spot.ok_or_else(|| {
            about(format!(
                "{} doesn't show in that view. Name another one in `of`, or say where it is with `at`.",
                if part.is_empty() { "the model" } else { part }
            ))
        })?,
    };
    let [to_x, to_y] = view.at(to);
    let (x, y, size) = (tag.needed("x")?, tag.needed("y")?, text_size(tag, size)?);
    let lines: Vec<&str> = match tag.content.contains('<') {
        true => vec![tag.content.trim()],
        false => tag.content.trim().lines().map(str::trim).collect(),
    };
    let low = y + (lines.len() as f32 - 1.0) * size * 1.2;
    let mut out = group(tag, line);
    let (anchor, start) = if (to_x - x).abs() < size * 1.5 {
        // Straight above or below the text.
        let from = if to_y < y { y - size } else { low + size * 0.4 };
        ("middle", format!("M{x} {from}"))
    } else {
        let side = if to_x < x { -1.0 } else { 1.0 };
        let (from, level) = (x + side * size * 0.4, y - size * 0.33);
        let bend = from + side * size;
        let bends = (to_x - bend) * side > 0.0;
        let bend = if bends {
            format!("L{bend} {level}")
        } else {
            String::new()
        };
        let anchor = if side < 0.0 { "start" } else { "end" };
        (anchor, format!("M{from} {level}{bend}"))
    };
    let (ink, dot) = (ink(tag), line * 3.2);
    write!(
        out,
        "<path d=\"{start}L{to_x} {to_y}\"/><circle cx=\"{to_x}\" cy=\"{to_y}\" r=\"{dot}\" {ink}/>\
         <text font-size=\"{size}\" text-anchor=\"{anchor}\" {ink}>"
    )
    .ok();
    for (i, text) in lines.iter().enumerate() {
        write!(
            out,
            "<tspan x=\"{x}\" y=\"{}\">{text}</tspan>",
            y + i as f32 * size * 1.2
        )
        .ok();
    }
    Ok(out + "</text></g>")
}

/// A length as people write it.
fn length(meters: f32, unit: &str) -> Result<String, String> {
    let (value, unit) = match unit {
        "" | "m" => (meters, "m"),
        "cm" => (meters * 100.0, "cm"),
        "mm" => (meters * 1000.0, "mm"),
        "km" => (meters / 1000.0, "km"),
        "ft" => (meters / 0.3048, "ft"),
        _ => return Err("`unit` is m, cm, mm, km or ft.".into()),
    };
    let digits = match value {
        v if v >= 99.95 || unit == "mm" => 0,
        v if v >= 9.995 || unit == "cm" => 1,
        _ => 2,
    };
    Ok(format!("{value:.digits$} {unit}"))
}

/// A line beside a part with how long or how high it is.
fn measure(tag: &Tag, view: &View, size: f32, line: f32) -> Result<String, String> {
    tag.allow(&["of", "part", "side", "offset", "unit"])?;
    if view.seen.finest == 0.0 {
        return Err(
            "Nothing can be measured in a view with perspective. Leave out its `lens`.".into(),
        );
    }
    let [left, top, right, bottom] = view.place(tag.text("part"))?.area;
    let meters = view.seen.finest;
    let ([left, top], [right, bottom]) = (view.at([left, top]), view.at([right, bottom]));
    let size = text_size(tag, size)?;
    let offset = tag.number("offset")?.unwrap_or(size * 2.0);
    // Along the measured side, and across it from the part to the line.
    let (from, to, near, away, upright) = match tag.get("side").unwrap_or("below") {
        "below" => (left, right, bottom, 1.0, false),
        "above" => (left, right, top, -1.0, false),
        "left" => (top, bottom, left, -1.0, true),
        "right" => (top, bottom, right, 1.0, true),
        _ => return Err("`side` is below, above, left or right.".into()),
    };
    let at = near + away * offset;
    let text = match tag.content.trim() {
        "" => length((to - from) / view.by * meters, tag.text("unit"))?,
        text => text.to_owned(),
    };
    let point = |along: f32, across: f32| {
        if upright {
            format!("{across} {along}")
        } else {
            format!("{along} {across}")
        }
    };
    let (gap, past) = (size * 0.3 * away, size * 0.35 * away);
    let mut out = group(tag, line);
    write!(out, "<path d=\"M{}L{}", point(from, at), point(to, at)).ok();
    for end in [from, to] {
        write!(out, "M{}L{}", point(end, near + gap), point(end, at + past)).ok();
    }
    write!(
        out,
        "\"/><path stroke=\"none\" {} d=\"",
        ink(tag).replace(" stroke=\"none\"", "")
    )
    .ok();
    // The arrows point outwards, and stand outside of a line that is too short for them.
    let long = size * 0.6;
    let inward = if to - from > long * 3.0 { 1.0 } else { -1.0 };
    for (end, back) in [(from, inward), (to, -inward)] {
        let (foot, half) = (end + back * long, long * 0.22);
        write!(
            out,
            "M{}L{}L{}Z",
            point(end, at),
            point(foot, at - half),
            point(foot, at + half)
        )
        .ok();
    }
    let middle = (from + to) / 2.0;
    let (x, y) = if upright {
        (at - size * 0.4, middle)
    } else {
        (middle, at - size * 0.4)
    };
    let turn = if upright {
        format!(" transform=\"rotate(-90 {x} {y})\"")
    } else {
        String::new()
    };
    write!(
        out,
        "\"/><text x=\"{x}\" y=\"{y}\" font-size=\"{size}\" text-anchor=\"middle\" {}{turn}>{text}</text></g>",
        ink(tag)
    )
    .ok();
    Ok(out)
}

/// A ruler for a view.
fn scale_bar(tag: &Tag, view: &View, size: f32, line: f32) -> Result<String, String> {
    tag.allow(&["of", "x", "y", "length", "unit"])?;
    if view.seen.finest == 0.0 {
        return Err("A view with perspective has no scale. Leave out its `lens`.".into());
    }
    let (x, y, size) = (tag.needed("x")?, tag.needed("y")?, text_size(tag, size)?);
    let meters = match tag.number("length")? {
        Some(meters) if meters > 0.0 => meters,
        Some(_) => return Err("`length` is above 0, in meters.".into()),
        None => {
            // The roundest one of up to a third of the view.
            let most = view.seen.size.0 * view.seen.finest / 3.0;
            let ten = 10f32.powf(most.log10().floor());
            let steps = [5.0, 2.0, 1.0].into_iter().find(|step| step * ten <= most);
            steps.unwrap_or(1.0) * ten
        }
    };
    let step = meters * view.meter() / 4.0;
    let high = size * 0.35;
    let mut out = group(tag, line);
    write!(
        out,
        "<rect x=\"{x}\" y=\"{y}\" width=\"{}\" height=\"{high}\"/>",
        step * 4.0
    )
    .ok();
    let ink = ink(tag);
    for i in [0.0, 2.0] {
        write!(
            out,
            "<rect x=\"{}\" y=\"{y}\" width=\"{step}\" height=\"{high}\" {ink}/>",
            x + i * step
        )
        .ok();
    }
    let unit = match tag.text("unit") {
        "" => "m",
        unit => unit,
    };
    let text = length(meters, unit)?;
    // A ruler is of a round length.
    let text = match text.split_once(' ') {
        Some((number, unit)) if number.contains('.') => {
            format!(
                "{} {unit}",
                number.trim_end_matches('0').trim_end_matches('.')
            )
        }
        _ => text,
    };
    for (at, text) in [(0.0, "0"), (step * 4.0, &*text)] {
        write!(
            out,
            "<text x=\"{}\" y=\"{}\" font-size=\"{size}\" text-anchor=\"middle\" {ink}>{text}</text>",
            x + at,
            y + high + size * 1.1
        )
        .ok();
    }
    Ok(out + "</g>")
}

/// Paper with fibres below everything.
fn paper(tag: &Tag, [x, y, w, h]: [f32; 4], size: [u32; 2], seed: u64) -> Result<String, String> {
    tag.allow(&[])?;
    let color = tag.get("color").unwrap_or("#f0ece2");
    let digits = color.strip_prefix('#').filter(|digits| digits.len() == 6);
    let digits = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
    let digits = digits.ok_or("`color` of <paper> is such as #1d4e89.")?;
    let color = [16, 8, 0].map(|by| (digits >> by & 255) as f32 / 255.0);
    let made = sketch::sheet(size[0] as usize, size[1] as usize, color, seed);
    let bytes = g1::doc::encode_jpeg(&made, 95).ok_or("The sheet is too large.")?;
    Ok(format!(
        "<image x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" preserveAspectRatio=\"none\" href=\"{}\"/>",
        address("jpeg", &bytes)
    ))
}

/// The files that a drawing names.
pub fn names(source: &str) -> Vec<String> {
    let all = tags(source).unwrap_or_default();
    let named = all.iter().filter_map(|tag| match &*tag.name {
        "model" => tag.get("src"),
        "image" => tag.get("href").or(tag.get("xlink:href")),
        _ => None,
    });
    let named = named.filter(|name| !name.starts_with("data:"));
    named.map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(source: &str) -> Result<Sheet, String> {
        let busy = Busy::new(std::path::Path::new("a.svg"), None, Step::Preparing);
        let none = |name: &str| Err(format!("There is no file {name}."));
        make(source, &Still::default(), &none, &busy, &|| false)
    }

    fn pixel(image: &Image, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * image.width() + x) * 4) as usize;
        [0, 1, 2].map(|i| image.pixels()[at + i])
    }

    #[test]
    fn elements_are_read_as_they_are_written() {
        let source = "<?xml version='1.0'?><!DOCTYPE svg>\n<!-- <model src='no'/> --><svg viewBox=\"0 0 9 9\">\
                      <model id='a' src='A &amp; B.blend'/><label of=\"a\" part='x>y'>One\ntwo</label>\
                      <image xlink:href='data:x'/><image href = \"c.png\" /></svg>";
        let all = tags(source).expect("tags");
        let names: Vec<&str> = all.iter().map(|tag| &*tag.name).collect();
        assert_eq!(names, ["svg", "model", "label", "image", "image"]);
        assert_eq!(all[2].content, "One\ntwo");
        assert_eq!(all[2].text("part"), "x>y");
        assert!(source[all[2].range.clone()].ends_with("</label>"));
        assert_eq!(names_of(source), ["A & B.blend", "c.png"]);
        for broken in [
            "<svg",
            "<svg a>",
            "<svg a=b>",
            "<svg a='b>",
            "<!-- ",
            "<svg><label>a",
        ] {
            assert!(tags(broken).is_err(), "{broken}");
        }
    }

    fn names_of(source: &str) -> Vec<String> {
        names(source)
    }

    #[test]
    fn a_drawing_without_models_needs_no_blender() {
        let made = paint(
            "<svg viewBox='-10 -10 20 10'><paper color='#1d4e89'/><rect width='5' height='5' y='-8' fill='#ff0000'/></svg>",
        )
        .expect("a picture");
        assert_eq!((made.image.width(), made.image.height()), (1600, 800));
        let [r, g, b] = pixel(&made.image, 1000, 300);
        assert!(r > 240 && g < 10 && b < 10);
        let [r, _, b] = pixel(&made.image, 300, 300);
        assert!(b > 100 && r < 60, "{r} {b}");
        // What is clear is white, as paper is.
        let clear = paint("<svg width='10' height='10'><filter id='f'/></svg>").expect("a picture");
        assert_eq!(pixel(&clear.image, 5, 5), [255; 3]);
        assert!(clear.about.contains("filter"), "{}", clear.about);
    }

    #[test]
    fn mistakes_are_named() {
        for (inside, says) in [
            ("<paper color='blue'/>", "#1d4e89"),
            ("<paper colour='#1d4e89'/>", "no `colour`"),
            ("<label x='1' y='1'>a</label>", "`of`"),
            ("<measure/>", "`of`"),
            ("<scalebar x='1' y='1'/>", "`of`"),
            (
                "<model src='a.blend' width='5' height='5'/>",
                "no file a.blend",
            ),
            (
                "<model src='a.blend' form='top' width='5' height='5'/>",
                "no `form`",
            ),
            (
                "<image href='https://example.org/a.png'/>",
                "There is no file",
            ),
        ] {
            let source = format!("<svg viewBox='0 0 9 9'>{inside}</svg>");
            let error = paint(&source).err().unwrap_or_default();
            assert!(error.contains(says), "{inside}: {error}");
        }
        for source in [
            "<p/>",
            "<svg/>",
            "<svg viewBox='0 0 0 9'/>",
            "<svg viewBox='0 0 900 9'/>",
        ] {
            assert!(paint(source).is_err(), "{source}");
        }
    }

    #[test]
    fn lengths_are_written_as_people_do() {
        let all = [
            (18.42, "", "18.4 m"),
            (4.806, "m", "4.81 m"),
            (9.996, "m", "10.0 m"),
            (120.4, "m", "120 m"),
            (0.254, "cm", "25.4 cm"),
            (3.048, "ft", "10.0 ft"),
        ];
        for (meters, unit, text) in all {
            assert_eq!(length(meters, unit).as_deref(), Ok(text));
        }
        assert!(length(1.0, "inch").is_err());
    }

    #[test]
    fn lines_lose_their_steps() {
        let stairs: Vec<(u32, u32)> = (0..300).map(|x| (x, x / 3)).collect();
        let lines = Lines {
            paths: vec![sketch::lines::Path {
                at: stairs,
                level: 2.0,
            }],
            ..Lines::default()
        };
        let made = smooth(&lines);
        assert!(made[0].1.len() <= 4, "{:?}", made[0].1);
        // A loop stays one.
        let round = |i: u32| (i as f32 / 200.0 * std::f32::consts::TAU).sin_cos();
        let ring = (0..200).map(|i| {
            (
                round(i).1.mul_add(50.0, 60.0) as u32,
                round(i).0.mul_add(50.0, 60.0) as u32,
            )
        });
        let lines = Lines {
            paths: vec![sketch::lines::Path {
                at: ring.collect(),
                level: 2.0,
            }],
            ..Lines::default()
        };
        assert!(smooth(&lines)[0].1.len() > 12);
    }
}

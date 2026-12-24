//! The box tree: what is laid out, made from the elements and their styles. Runs of text between
//! blocks get blocks of their own, so a box holds either blocks or lines, never both.

use std::rc::Rc;

use g1_core::HashMap;

use crate::html::{BODY, Dom, Element, HTML, Kind, NodeId};
use crate::image::Picture;
use crate::style::{Display, ListStyle, Style, StyleTree};

pub(crate) type BoxId = u32;

#[derive(Debug)]
pub(crate) struct BoxNode {
    pub(crate) style: Rc<Style>,
    pub(crate) node: NodeId,
    /// One more than the index of its target in `BoxTree::targets`; 0 when it leads nowhere.
    pub(crate) link: u32,
    /// Whether an address can point here.
    pub(crate) anchor: bool,
    pub(crate) marker: Option<Marker>,
    /// Columns and rows a table cell takes.
    pub(crate) span: (usize, usize),
    pub(crate) content: Content,
}

#[derive(Debug)]
pub(crate) enum Content {
    /// Blocks, or the items of a flex, grid or table.
    Blocks(Vec<BoxId>),
    /// Lines of text.
    Lines(Vec<BoxId>),
    /// A part of a line.
    Span(Vec<BoxId>),
    Text(String),
    Break,
    Replaced(Replaced),
}

#[derive(Debug)]
pub(crate) struct Replaced {
    pub(crate) image: Option<usize>,
    pub(crate) size: Option<(f32, f32)>,
    /// Whether it gets as wide as there is space, like a drawing that has only a shape.
    pub(crate) fills: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Marker {
    Text(String),
    Bullet(ListStyle),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Url(String),
    /// Opens or closes this `<details>`.
    Toggle(NodeId),
}

#[derive(Default, Debug)]
pub(crate) struct BoxTree {
    pub(crate) boxes: Vec<BoxNode>,
    pub(crate) targets: Vec<Target>,
}

pub(crate) struct Source<'a> {
    pub(crate) dom: &'a Dom,
    pub(crate) styles: &'a StyleTree,
    /// The pictures by the node that shows them. The drawings of `styles` come after them.
    pub(crate) images: &'a HashMap<NodeId, usize>,
    pub(crate) pictures: &'a [Picture],
    /// `<details>` elements whose state was switched.
    pub(crate) toggled: &'a [NodeId],
}

struct Builder<'a> {
    source: Source<'a>,
    defaults: Style,
    tree: BoxTree,
    counters: HashMap<NodeId, i32>,
}

/// The boxes of a page; the last one is the root.
pub(crate) fn build(source: Source) -> BoxTree {
    let mut builder = Builder {
        source,
        defaults: Style::default(),
        tree: BoxTree::default(),
        counters: HashMap::default(),
    };
    let mut root = Vec::new();
    builder.add(HTML, 0, &mut root);
    if root.is_empty() {
        let style = Rc::new(Style {
            display: Display::Flow,
            inline: false,
            ..Style::default()
        });
        builder.push(style, HTML, 0, Content::Blocks(Vec::new()));
    }
    builder.tree
}

fn is_open(source: &Source, id: NodeId, element: &Element) -> bool {
    element.attribute("open").is_some() != source.toggled.contains(&id)
}

impl Builder<'_> {
    fn push(&mut self, style: Rc<Style>, node: NodeId, link: u32, content: Content) -> BoxId {
        self.tree.boxes.push(BoxNode {
            style,
            node,
            link,
            anchor: false,
            marker: None,
            span: (1, 1),
            content,
        });
        self.tree.boxes.len() as BoxId - 1
    }

    fn target(&mut self, target: Target) -> u32 {
        self.tree.targets.push(target);
        self.tree.targets.len() as u32
    }

    fn style_of(&self, id: BoxId) -> &Rc<Style> {
        &self.tree.boxes[id as usize].style
    }

    /// Adds the boxes of node `id` to `out`.
    fn add(&mut self, id: NodeId, link: u32, out: &mut Vec<BoxId>) {
        let dom = self.source.dom;
        let element = match &dom.node(id).kind {
            Kind::Text(text) => {
                let parent = self.source.styles.nodes[dom.node(id).parent as usize].clone();
                if let Some(style) = parent {
                    let text = Content::Text(text.clone());
                    let inherited = Rc::new(style.inherited(&self.defaults));
                    out.push(self.push(inherited, id, link, text));
                }
                return;
            }
            Kind::Element(element) => element,
        };
        let Some(style) = self.source.styles.nodes[id as usize].clone() else {
            return;
        };
        if style.display == Display::None {
            return;
        }
        let link = match element.tag.as_str() {
            "a" | "area" => match element.attribute("href") {
                Some(href) => self.target(Target::Url(href.trim().to_owned())),
                None => link,
            },
            "summary" if dom.tag(dom.node(id).parent) == "details" => {
                self.target(Target::Toggle(dom.node(id).parent))
            }
            _ => link,
        };
        let first = out.len();
        self.element_box(id, element, style, link, out);
        for &added in &out[first..] {
            let node = &mut self.tree.boxes[added as usize];
            if node.node == id {
                node.anchor =
                    element.attribute("id").is_some() || element.attribute("name").is_some();
            }
        }
    }

    fn element_box(
        &mut self,
        id: NodeId,
        element: &Element,
        style: Rc<Style>,
        link: u32,
        out: &mut Vec<BoxId>,
    ) {
        if element.tag == "br" {
            out.push(self.push(style, id, link, Content::Break));
            return;
        }
        if let Some(replaced) = self.replaced(id, element) {
            out.push(self.push(style, id, link, Content::Replaced(replaced)));
            return;
        }
        let mut children = Vec::new();
        self.children(id, element, &style, link, &mut children);
        if style.display == Display::Contents {
            out.append(&mut children);
            return;
        }
        let new = self.container(style, id, link, children);
        if matches!(element.tag.as_str(), "td" | "th") {
            let span = |name: &str, most: usize| {
                let value = element.attribute(name).and_then(|v| v.trim().parse().ok());
                value.unwrap_or(1usize).clamp(1, most)
            };
            self.tree.boxes[new as usize].span = (span("colspan", 200), span("rowspan", 5000));
        }
        out.push(new);
    }

    /// The boxes in an element, those of its `::before` and `::after` included.
    fn children(
        &mut self,
        id: NodeId,
        element: &Element,
        style: &Rc<Style>,
        link: u32,
        out: &mut Vec<BoxId>,
    ) {
        let dom = self.source.dom;
        if style.list_item
            && style.list_inside
            && let Some(Marker::Text(text)) = self.marker(id, style)
        {
            self.text(style, id, link, &format!("{text} "), out);
        }
        if element.tag == "summary" {
            let parent = dom.node(id).parent;
            if let Some(details) = dom.element(parent).filter(|e| e.tag == "details") {
                let open = is_open(&self.source, parent, details);
                let arrow = if open { "▾ " } else { "▸ " };
                self.text(style, id, link, arrow, out);
            }
        }
        self.generated(self.source.styles.before.get(&id).cloned(), id, link, out);
        if let Some(text) = control_text(dom, id, element) {
            self.text(style, id, link, &text, out);
        } else {
            let closed = element.tag == "details" && !is_open(&self.source, id, element);
            for child in dom.children(id) {
                if !closed || dom.tag(child) == "summary" {
                    self.add(child, link, out);
                }
            }
        }
        self.generated(self.source.styles.after.get(&id).cloned(), id, link, out);
    }

    fn text(&mut self, style: &Rc<Style>, id: NodeId, link: u32, text: &str, out: &mut Vec<BoxId>) {
        let inherited = Rc::new(style.inherited(&self.defaults));
        out.push(self.push(inherited, id, link, Content::Text(text.to_owned())));
    }

    fn generated(&mut self, style: Option<Rc<Style>>, id: NodeId, link: u32, out: &mut Vec<BoxId>) {
        let Some(style) = style else { return };
        let mut children = Vec::new();
        if let Some(text) = style.content.clone().filter(|t| !t.is_empty()) {
            self.text(&style, id, link, &text, &mut children);
        }
        out.push(self.container(style, id, link, children));
    }

    fn container(
        &mut self,
        style: Rc<Style>,
        id: NodeId,
        link: u32,
        children: Vec<BoxId>,
    ) -> BoxId {
        let marker = (style.list_item && !style.list_inside)
            .then(|| self.marker(id, &style))
            .flatten();
        let content = match style.display {
            Display::Inline if !children.iter().any(|&c| self.is_block(c)) => {
                return self.push(style, id, link, Content::Span(children));
            }
            Display::Inline => {
                let block = Rc::new(Style {
                    display: Display::Flow,
                    inline: false,
                    ..(*style).clone()
                });
                let blocks = self.wrap_lines(&style, id, link, children, false);
                return self.push(block, id, link, Content::Blocks(blocks));
            }
            Display::Flex | Display::Grid => {
                Content::Blocks(self.wrap_lines(&style, id, link, children, true))
            }
            Display::Table
            | Display::RowGroup
            | Display::HeadGroup
            | Display::FootGroup
            | Display::Row => Content::Blocks(self.wrap_lines(&style, id, link, children, false)),
            _ if children.iter().any(|&c| self.is_block(c)) => {
                Content::Blocks(self.wrap_lines(&style, id, link, children, false))
            }
            _ => Content::Lines(children),
        };
        let new = self.push(style, id, link, content);
        self.tree.boxes[new as usize].marker = marker;
        new
    }

    /// Whether the box stands below what comes before it.
    fn is_block(&self, id: BoxId) -> bool {
        let style = self.style_of(id);
        !style.inline && !style.floats() && !style.leaves_flow()
    }

    fn is_blank(&self, id: BoxId) -> bool {
        let node = &self.tree.boxes[id as usize];
        matches!(&node.content, Content::Text(t) if t.trim_ascii().is_empty())
    }

    /// Puts runs of inline boxes into blocks. As items, each box that isn't text stands alone.
    fn wrap_lines(
        &mut self,
        style: &Rc<Style>,
        id: NodeId,
        link: u32,
        children: Vec<BoxId>,
        items: bool,
    ) -> Vec<BoxId> {
        let mut out = Vec::new();
        let mut line: Vec<BoxId> = Vec::new();
        for child in children.into_iter().map(Some).chain([None]) {
            let text = |b: &Builder, c: BoxId| {
                matches!(b.tree.boxes[c as usize].content, Content::Text(_))
            };
            let joins = child.is_some_and(|c| match items {
                true => text(self, c),
                false => !self.is_block(c),
            });
            if let Some(child) = child.filter(|_| joins) {
                line.push(child);
                continue;
            }
            let mut run = std::mem::take(&mut line);
            let in_line = |c: &BoxId| {
                let style = self.style_of(*c);
                !self.is_blank(*c) && !style.floats() && !style.leaves_flow()
            };
            if !run.iter().any(in_line) {
                run.retain(|&c| !self.is_blank(c));
                out.append(&mut run);
            } else {
                let anonymous = Rc::new(Style {
                    display: Display::Flow,
                    inline: false,
                    ..style.inherited(&self.defaults)
                });
                out.push(self.push(anonymous, id, link, Content::Lines(run)));
            }
            let Some(child) = child else { break };
            let own = self.style_of(child).clone();
            if items && own.inline {
                let display = match own.display {
                    Display::Inline => Display::FlowRoot,
                    other => other,
                };
                let node = &mut self.tree.boxes[child as usize];
                node.style = Rc::new(Style {
                    display,
                    inline: false,
                    ..(*own).clone()
                });
                if let Content::Span(children) = &mut node.content {
                    node.content = Content::Lines(std::mem::take(children));
                }
            }
            out.push(child);
        }
        out
    }

    fn replaced(&self, id: NodeId, element: &Element) -> Option<Replaced> {
        let attribute = |name: &str| -> Option<f32> {
            let value = element.attribute(name)?;
            value.trim().trim_end_matches("px").parse().ok()
        };
        let sized = |width: f32, height: f32| {
            let size = (attribute("width"), attribute("height"));
            (size.0.unwrap_or(width), size.1.unwrap_or(height))
        };
        let size = match element.tag.as_str() {
            "img" => {
                let Some(&image) = self.source.images.get(&id) else {
                    // Without its image, an `<img>` shows its description as text.
                    return element
                        .attribute("alt")
                        .is_none_or(|alt| alt.trim().is_empty())
                        .then_some(Replaced {
                            image: None,
                            size: None,
                            fills: false,
                        });
                };
                return Some(self.picture(image));
            }
            "svg" => {
                let drawings = &self.source.styles.drawings;
                let first = self.source.pictures.len() - drawings.len();
                let drawing = *self.source.styles.drawn.get(&id)?;
                return Some(self.picture(first + drawing));
            }
            "canvas" | "iframe" | "video" | "object" | "embed" => sized(300.0, 150.0),
            "audio" => (300.0, 54.0),
            _ => return None,
        };
        Some(Replaced {
            image: None,
            size: Some(size),
            fills: false,
        })
    }

    fn picture(&self, index: usize) -> Replaced {
        let picture = &self.source.pictures[index];
        Replaced {
            image: Some(index),
            size: Some(picture.size()),
            fills: picture.fills(),
        }
    }

    fn marker(&mut self, id: NodeId, style: &Style) -> Option<Marker> {
        let dom = self.source.dom;
        let list = dom.node(id).parent;
        let number = |id: NodeId, name: &str| -> Option<i32> {
            dom.element(id)?.attribute(name)?.trim().parse().ok()
        };
        let next = self.counters.get(&list).map(|n| n.saturating_add(1));
        let value = number(id, "value")
            .or(next)
            .or_else(|| number(list, "start"))
            .unwrap_or(1);
        self.counters.insert(list, value);
        Some(match style.list {
            ListStyle::None => return None,
            ListStyle::Disc | ListStyle::Circle | ListStyle::Square => {
                if style.list_inside {
                    let bullet = match style.list {
                        ListStyle::Circle => "◦",
                        ListStyle::Square => "▪",
                        _ => "•",
                    };
                    return Some(Marker::Text(bullet.into()));
                }
                Marker::Bullet(style.list)
            }
            ListStyle::Decimal => Marker::Text(format!("{value}.")),
            ListStyle::DecimalZero => Marker::Text(format!("{value:02}.")),
            ListStyle::Alpha { upper } => Marker::Text(cased(alphabetic(value), upper)),
            ListStyle::Roman { upper } => Marker::Text(cased(roman(value), upper)),
        })
    }
}

fn cased(text: String, upper: bool) -> String {
    let text = if upper { text.to_uppercase() } else { text };
    format!("{text}.")
}

fn alphabetic(value: i32) -> String {
    if value < 1 {
        return value.to_string();
    }
    let mut out = Vec::new();
    let mut rest = value as u32;
    while rest > 0 {
        rest -= 1;
        out.push(b'a' + (rest % 26) as u8);
        rest /= 26;
    }
    out.iter().rev().map(|&b| char::from(b)).collect()
}

fn roman(value: i32) -> String {
    const STEPS: [(i32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    if !(1..4000).contains(&value) {
        return value.to_string();
    }
    let mut out = String::new();
    let mut rest = value;
    for (step, letters) in STEPS {
        while rest >= step {
            out.push_str(letters);
            rest -= step;
        }
    }
    out
}

/// What a form control, or an image that isn't there, shows as text.
fn control_text(dom: &Dom, id: NodeId, element: &Element) -> Option<String> {
    let attribute = |name: &str| element.attribute(name).unwrap_or("");
    match element.tag.as_str() {
        "img" => Some(attribute("alt").to_owned()),
        "input" => {
            let kind = attribute("type").to_ascii_lowercase();
            let value = attribute("value");
            Some(match kind.as_str() {
                "checkbox" | "radio" | "color" | "range" | "image" => String::new(),
                "submit" if value.is_empty() => "Submit".into(),
                "reset" if value.is_empty() => "Reset".into(),
                "file" => "Choose File".into(),
                "password" => "•".repeat(value.chars().count()),
                _ if value.is_empty() => attribute("placeholder").to_owned(),
                _ => value.to_owned(),
            })
        }
        "textarea" => {
            let text = dom.text(id);
            Some(if text.is_empty() {
                attribute("placeholder").to_owned()
            } else {
                text
            })
        }
        _ => None,
    }
}

pub(crate) fn is_page(node: NodeId) -> bool {
    matches!(node, HTML | BODY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lists() {
        assert_eq!(alphabetic(1), "a");
        assert_eq!(alphabetic(28), "ab");
        assert_eq!(alphabetic(0), "0");
        assert_eq!(roman(1994), "mcmxciv");
        assert_eq!(roman(4000), "4000");
    }
}

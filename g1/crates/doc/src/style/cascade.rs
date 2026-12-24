//! Finds the declarations of every element and computes its style. Elements with the same parent
//! style and the same declarations share one `Style`.

use std::rc::Rc;
use std::sync::Arc;

use g1_core::HashMap;

use crate::css::selector::{Part, Selector};
use crate::css::value::{Units, substitute};
use crate::css::{Declaration, Media, Sheet, declarations};
use crate::fonts::Fonts;
use crate::html::{Dom, HTML, Kind, NodeId};
use crate::image::Pictures;
use crate::svg::{self, Drawing};

use super::apply::{Context, apply};
use super::hints::{hints, svg_hints};
use super::{Display, Ink, Position, Side, Style};

/// Style sheets ready to be matched: rules listed by what their last part asks for.
#[derive(Debug, Default)]
pub(crate) struct Sheets {
    sheets: Vec<Sheet>,
    by_id: HashMap<String, Vec<Entry>>,
    by_class: HashMap<String, Vec<Entry>>,
    by_tag: HashMap<String, Vec<Entry>>,
    other: Vec<Entry>,
    /// Whether attributes and the author's own sheets count.
    plain: bool,
    /// What addresses in the page itself are relative to.
    base: String,
}

/// A selector: its sheet, rule and place in the rule's list. Sheet 0 is the browser's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Entry {
    sheet: u16,
    rule: u32,
    selector: u32,
}

fn browser_sheet(quirks: bool) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.add(include_str!("browser.css"), "", &mut |_| None);
    if quirks {
        sheet.add(include_str!("quirks.css"), "", &mut |_| None);
    }
    sheet
}

impl Sheets {
    /// The browser's own rules, with those for pages without a document type, and the page's.
    pub(crate) fn page(author: Sheet, quirks: bool, base: String) -> Sheets {
        let mut sheets = Sheets::index(vec![browser_sheet(quirks), author], false);
        sheets.base = base;
        sheets
    }

    /// The browser's own rules followed by `source`, for pages shown without their styles.
    pub(crate) fn reader(source: &str) -> Sheets {
        let mut sheet = Sheet::default();
        sheet.add(source, "", &mut |_| None);
        Sheets::index(vec![browser_sheet(false), sheet], true)
    }

    fn index(sheets: Vec<Sheet>, plain: bool) -> Sheets {
        let mut out = Sheets {
            plain,
            ..Sheets::default()
        };
        for (s, sheet) in sheets.iter().enumerate() {
            for (r, rule) in sheet.rules.iter().enumerate() {
                for (i, selector) in rule.selectors.iter().enumerate() {
                    let entry = Entry {
                        sheet: s as u16,
                        rule: r as u32,
                        selector: i as u32,
                    };
                    out.list_for(selector).push(entry);
                }
            }
        }
        out.sheets = sheets;
        out
    }

    fn list_for(&mut self, selector: &Selector) -> &mut Vec<Entry> {
        let subject = selector.subject();
        if let Some(id) = &subject.id {
            self.by_id.entry(id.clone()).or_default()
        } else if let Some(class) = subject.classes.first() {
            self.by_class.entry(class.clone()).or_default()
        } else if let Some(tag) = &subject.tag {
            self.by_tag.entry(tag.clone()).or_default()
        } else {
            &mut self.other
        }
    }

    fn selector(&self, entry: Entry) -> &Selector {
        let rule = &self.sheets[usize::from(entry.sheet)].rules[entry.rule as usize];
        &rule.selectors[entry.selector as usize]
    }

    fn declarations(&self, entry: Entry) -> &[Declaration] {
        &self.sheets[usize::from(entry.sheet)].rules[entry.rule as usize].declarations
    }

    /// Which media queries hold.
    pub(crate) fn media(&self, media: &Media) -> Vec<Vec<bool>> {
        let answers = |sheet: &Sheet| sheet.media.iter().map(|q| media.matches(q)).collect();
        self.sheets.iter().map(answers).collect()
    }

    /// The rules for `id`, weakest first, for the element and its `::before` and `::after`.
    fn matching(&self, dom: &Dom, id: NodeId, media: &[Vec<bool>]) -> [Vec<Entry>; 3] {
        let mut found: [Vec<Entry>; 3] = Default::default();
        let Some(element) = dom.element(id) else {
            return found;
        };
        let none: &[Entry] = &[];
        let list = |map: &'_ HashMap<String, Vec<Entry>>, key: &str| -> Vec<Entry> {
            map.get(key).map_or(none, Vec::as_slice).to_vec()
        };
        let mut candidates = self.other.clone();
        candidates.extend(list(&self.by_tag, &element.tag));
        if let Some(id) = element.attribute("id") {
            candidates.extend(list(&self.by_id, id));
        }
        for class in element
            .attribute("class")
            .unwrap_or("")
            .split_ascii_whitespace()
        {
            candidates.extend(list(&self.by_class, class));
        }
        for entry in candidates {
            let sheet = usize::from(entry.sheet);
            let rule = &self.sheets[sheet].rules[entry.rule as usize];
            let selector = self.selector(entry);
            if rule.media.iter().all(|&m| media[sheet][m]) && selector.matches(dom, id) {
                found[match selector.part {
                    Part::Whole => 0,
                    Part::Before => 1,
                    Part::After => 2,
                }]
                .push(entry);
            }
        }
        for list in &mut found {
            list.sort_by_key(|&e| (e.sheet, self.selector(e).specificity, e.rule));
            list.dedup_by_key(|e| (e.sheet, e.rule));
        }
        found
    }
}

/// The styles of a page for one viewport.
#[derive(Default)]
pub(crate) struct StyleTree {
    /// By node; `None` for text and for what is in an element that isn't displayed.
    pub(crate) nodes: Vec<Option<Rc<Style>>>,
    pub(crate) before: HashMap<NodeId, Rc<Style>>,
    pub(crate) after: HashMap<NodeId, Rc<Style>>,
    pub(crate) drawings: Vec<Arc<Drawing>>,
    /// The drawing of each `<svg>` in the page.
    pub(crate) drawn: HashMap<NodeId, usize>,
}

/// What a `StyleTree` depends on: it holds as long as these stay the same.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Watched {
    pub(crate) media: Vec<Vec<bool>>,
    /// Set when a unit of the viewport's size was used.
    pub(crate) viewport: Option<(f32, f32)>,
}

type Key = (*const Style, Vec<Entry>, String, String);

pub(crate) struct Cascade<'a> {
    pub(crate) dom: &'a Dom,
    sheets: &'a Sheets,
    pub(crate) fonts: &'a mut Fonts,
    pub(crate) pictures: &'a Pictures,
    /// Elements by their `id`, once one was looked for.
    ids: Option<HashMap<String, NodeId>>,
    media: &'a [Vec<bool>],
    pub(crate) viewport: (f32, f32),
    uses_viewport: bool,
    pub(crate) rem: f32,
    defaults: Style,
    shared: HashMap<Key, Rc<Style>>,
    out: StyleTree,
}

/// Computes the style of every node.
pub(crate) fn compute(
    dom: &Dom,
    sheets: &Sheets,
    fonts: &mut Fonts,
    media: &Media,
    pictures: &Pictures,
) -> (StyleTree, Watched) {
    let answers = sheets.media(media);
    let mut cascade = Cascade {
        dom,
        sheets,
        fonts,
        pictures,
        ids: None,
        media: &answers,
        viewport: (media.width, media.height),
        uses_viewport: false,
        rem: 16.0,
        defaults: Style::default(),
        shared: HashMap::default(),
        out: StyleTree::default(),
    };
    cascade.out.nodes.resize(dom.nodes.len(), None);
    let root = Rc::new(Style::default());
    cascade.visit(HTML, &root);
    let viewport = cascade.uses_viewport.then_some(cascade.viewport);
    let tree = cascade.out;
    let watched = Watched {
        media: answers,
        viewport,
    };
    (tree, watched)
}

impl Cascade<'_> {
    fn visit(&mut self, id: NodeId, parent: &Rc<Style>) {
        let Some(element) = self.dom.element(id) else {
            return;
        };
        let [own, before, after] = self.sheets.matching(self.dom, id, self.media);
        let (mut hint, mut inline) = (String::new(), String::new());
        if !self.sheets.plain {
            hint = hints(self.dom, id, element);
            inline = element.attribute("style").unwrap_or("").to_owned();
        } else if element.tag == "ol" || element.tag == "li" {
            hint = element
                .attribute("type")
                .map_or(String::new(), |_| hints(self.dom, id, element));
        }
        let drawing = element.tag == "svg";
        if drawing {
            hint.push_str(&svg_hints(element));
            if self.sheets.plain {
                hint.push_str(&hints(self.dom, id, element));
                inline = element.attribute("style").unwrap_or("").to_owned();
            }
        }
        let style = self.style(parent, own, hint, inline);
        if drawing {
            if style.display != Display::None
                && let Some(drawing) = svg::build(self, id, &style)
            {
                self.out.drawn.insert(id, self.out.drawings.len());
                self.out.drawings.push(Arc::new(drawing));
            }
            self.out.nodes[id as usize] = Some(style);
            return;
        }
        if id == HTML {
            self.rem = style.font_size;
        }
        let shown = style.display != Display::None;
        if shown {
            for (list, after) in [(before, false), (after, true)] {
                if list.is_empty() {
                    continue;
                }
                let part = self.style(&style, list, String::new(), String::new());
                if part.content.is_some() && part.display != Display::None {
                    let map = if after {
                        &mut self.out.after
                    } else {
                        &mut self.out.before
                    };
                    map.insert(id, part);
                }
            }
            let mut child = self.dom.node(id).first;
            while child != crate::html::NONE {
                if matches!(self.dom.node(child).kind, Kind::Element(_)) {
                    self.visit(child, &style);
                }
                child = self.dom.node(child).next;
            }
        }
        self.out.nodes[id as usize] = Some(style);
    }

    /// The style of the element `id` of a drawing, in one with the style `parent`.
    pub(crate) fn drawn(&mut self, id: NodeId, parent: &Rc<Style>) -> Rc<Style> {
        let [own, ..] = self.sheets.matching(self.dom, id, self.media);
        let element = self.dom.element(id);
        let hint = element.map_or(String::new(), svg_hints);
        let inline = element.and_then(|e| e.attribute("style")).unwrap_or("");
        self.style(parent, own, hint, inline.to_owned())
    }

    /// A style for what is defined apart from where it is used, such as a pattern: the text of
    /// `style`, but not how its shapes are filled and drawn.
    pub(crate) fn fresh(&self, style: &Style) -> Rc<Style> {
        Rc::new(Style {
            ink: Rc::new(Ink::default()),
            ..style.inherited(&self.defaults)
        })
    }

    /// The first element with this `id`.
    pub(crate) fn named(&mut self, name: &str) -> Option<NodeId> {
        let dom = self.dom;
        let ids = self.ids.get_or_insert_with(|| {
            let mut ids = HashMap::default();
            for id in 0..dom.nodes.len() as NodeId {
                if let Some(name) = dom.element(id).and_then(|e| e.attribute("id")) {
                    ids.entry(name.to_owned()).or_insert(id);
                }
            }
            ids
        });
        ids.get(name).copied()
    }

    fn style(
        &mut self,
        parent: &Rc<Style>,
        rules: Vec<Entry>,
        hint: String,
        inline: String,
    ) -> Rc<Style> {
        let key: Key = (Rc::as_ptr(parent), rules, hint, inline);
        if let Some(style) = self.shared.get(&key) {
            return style.clone();
        }
        let style = Rc::new(self.compute(parent, &key.1, &key.2, &key.3));
        self.shared.insert(key, style.clone());
        // Keeps the parent alive, so its address can't come to stand for another style.
        self.shared
            .entry((
                Rc::as_ptr(parent),
                Vec::new(),
                "parent".into(),
                String::new(),
            ))
            .or_insert_with(|| parent.clone());
        style
    }

    fn compute(&mut self, parent: &Style, rules: &[Entry], hint: &str, inline: &str) -> Style {
        let base = &self.sheets.base;
        let (hint, inline) = (declarations(hint, base), declarations(inline, base));
        let author = rules.partition_point(|e| e.sheet == 0);
        let sheets = self.sheets;
        let mut order: Vec<&Declaration> = Vec::new();
        for &rule in &rules[..author] {
            order.extend(sheets.declarations(rule));
        }
        order.extend(&hint);
        for &rule in &rules[author..] {
            order.extend(sheets.declarations(rule));
        }
        order.extend(&inline);
        order.sort_by_key(|d| d.important);

        let mut style = parent.inherited(&self.defaults);
        if order.iter().any(|d| d.name.starts_with("--")) {
            let mut variables = (*style.variables).clone();
            for d in order.iter().filter(|d| d.name.starts_with("--")) {
                if d.value == "initial" {
                    variables.remove(&d.name);
                } else {
                    variables.insert(d.name.clone(), d.value.clone());
                }
            }
            style.variables = Rc::new(variables);
        }
        let values: Vec<(&str, String)> = order
            .iter()
            .filter(|d| !d.name.starts_with("--"))
            .filter_map(|d| {
                let value = if d.value.contains("var(") {
                    substitute(&d.value, &style.variables)?
                } else {
                    d.value.clone()
                };
                Some((d.name.as_str(), value))
            })
            .collect();
        self.uses_viewport |= values.iter().any(|(_, v)| uses_viewport(v));

        let mut context = Context {
            parent,
            defaults: &self.defaults,
            units: Units {
                em: parent.font_size,
                rem: self.rem,
                ch: parent.font_size * 0.5,
                viewport: self.viewport,
            },
        };
        let font = |name: &str| name.starts_with("font");
        for (name, value) in values.iter().filter(|v| font(v.0)) {
            apply(&mut style, name, value, &context);
        }
        if !style.size_set && is_small(&style) != is_small(parent) {
            style.font_size *= if is_small(&style) {
                13.0 / 16.0
            } else {
                16.0 / 13.0
            };
        }
        let face = self.fonts.face(&style.families, style.weight, style.italic);
        context.units.em = style.font_size;
        context.units.ch = self.fonts.advance(face, '0') * style.font_size;
        for (name, value) in values.iter().filter(|v| !font(v.0)) {
            apply(&mut style, name, value, &context);
        }
        settle(&mut style);
        style
    }
}

fn uses_viewport(value: &str) -> bool {
    let bytes = value.as_bytes();
    let unit = |i: usize| {
        i > 0 && bytes[i - 1].is_ascii_digit()
            || matches!(bytes.get(i.wrapping_sub(1)), Some(b's' | b'l' | b'd'))
    };
    ["vw", "vh", "vmin", "vmax"]
        .iter()
        .any(|u| value.match_indices(u).any(|(i, _)| unit(i)))
        || ["min(", "max(", "clamp("].iter().any(|f| value.contains(f)) && value.contains('%')
}

/// Whether browsers make this text smaller: plain `monospace` is 13 pixels where others are 16.
fn is_small(style: &Style) -> bool {
    &*style.families == "monospace"
}

/// Applies what follows from combinations of properties.
fn settle(style: &mut Style) {
    style.show_text_in_its_backdrop();
    if style.floats() || style.leaves_flow() {
        style.inline = false;
        if matches!(style.display, Display::Inline | Display::Contents) {
            style.display = Display::Flow;
        }
    }
    if style.leaves_flow() {
        style.float = Side::None;
    }
    if style.position == Position::Static {
        style.inset = Style::default().inset;
    }
}

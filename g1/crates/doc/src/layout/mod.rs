//! Layout: places the boxes of a page for a width. Blocks, margins and floats are here; lines of
//! text, flex, grid and tables have their own files. Everything placed becomes an `Item` at its
//! place on the page, in the order it is painted.
//!
//! Containers that need the height of something before they can place it `measure` it first, which
//! lays it out, takes everything back and remembers the result.

pub(crate) mod boxes;
mod flex;
mod grid;
mod lines;
mod table;

use std::rc::Rc;

use g1_core::HashMap;
use g1_ui::{Color, Rect};

use crate::fonts::{Face, Fonts};
use crate::html::{BODY, NodeId};
use crate::style::{
    BOTTOM, Backdrop, BoxShadow, Decoration, Display, LEFT, ListStyle, Overflow, Position, RIGHT,
    Side, Size, Stroke, Style, TOP, TextAlign,
};

use boxes::{BoxId, BoxNode, Content, Marker, is_page};

/// The width for finding out how wide a box would like to be.
const WIDEST: f32 = 1e6;

/// Something to paint, at its place on the page.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) rect: Rect,
    /// One more than the index in `Layout::groups`, or 0.
    pub(crate) group: u32,
    pub(crate) link: u32,
    pub(crate) opacity: f32,
    pub(crate) look: Look,
}

#[derive(Clone, Debug)]
pub(crate) enum Look {
    Box(Rc<BoxLook>),
    Text(TextLook),
    Image { index: usize, radius: f32 },
}

#[derive(Clone, Debug)]
pub(crate) struct BoxLook {
    pub(crate) background: Color,
    pub(crate) backdrop: Rc<Backdrop>,
    /// What the backdrop is placed in, when that is not the box itself.
    pub(crate) around: Option<Rect>,
    pub(crate) padding: [f32; 4],
    pub(crate) border: [(f32, Color, Stroke); 4],
    pub(crate) radius: f32,
    pub(crate) shadows: Rc<[BoxShadow]>,
}

/// A stretch of `Layout::text` on one line in one style.
#[derive(Clone, Debug)]
pub(crate) struct TextLook {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) face: Face,
    pub(crate) size: f32,
    pub(crate) color: Color,
    pub(crate) baseline: f32,
    /// Added after every character, and after every space on top of that.
    pub(crate) spacing: f32,
    pub(crate) word_spacing: f32,
    pub(crate) decoration: Decoration,
    pub(crate) decoration_color: Color,
}

#[derive(Clone, Debug)]
pub(crate) enum GroupKind {
    Clip,
    /// Scrolls content of this size.
    Scroll(f32, f32),
    /// Stays in place while the page scrolls.
    Fixed,
}

/// What a box with `overflow` or `position: fixed` does to everything in it.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub(crate) parent: u32,
    pub(crate) rect: Rect,
    pub(crate) radius: f32,
    pub(crate) kind: GroupKind,
}

#[derive(Default)]
pub(crate) struct Layout {
    pub(crate) items: Vec<Item>,
    pub(crate) groups: Vec<Group>,
    /// Where nodes with an `id` or `name` are, down the page.
    pub(crate) anchors: Vec<(NodeId, f32)>,
    /// All text in reading order, as it is copied.
    pub(crate) text: String,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// What the page paints behind everything, if it says.
    pub(crate) background: Color,
}

/// The size percentages are of.
#[derive(Clone, Copy, Debug)]
struct Space {
    w: f32,
    h: Option<f32>,
}

/// Collapsing margins: the largest one and the most negative one.
#[derive(Clone, Copy, Debug, Default)]
struct Margin {
    most: f32,
    least: f32,
}

impl Margin {
    fn of(value: f32) -> Margin {
        Margin {
            most: value.max(0.0),
            least: value.min(0.0),
        }
    }

    fn with(self, other: Margin) -> Margin {
        Margin {
            most: self.most.max(other.most),
            least: self.least.min(other.least),
        }
    }

    fn used(self) -> f32 {
        self.most + self.least
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Placed {
    height: f32,
    /// The margin below that is still to be collapsed with what follows.
    bottom: Margin,
}

#[derive(Default)]
struct Floats {
    list: Vec<(Rect, Side)>,
}

impl Floats {
    /// The free stretch from `x` to `x + w` for something `h` high at `y`.
    fn band(&self, y: f32, h: f32, x: f32, w: f32) -> (f32, f32) {
        let (mut left, mut right) = (x, x + w);
        for (r, side) in &self.list {
            if r.y < y + h.max(1.0) && r.bottom() > y {
                match side {
                    Side::Left => left = left.max(r.right()),
                    _ => right = right.min(r.x),
                }
            }
        }
        (left, right.max(left))
    }

    /// The first bottom edge below `y`.
    fn next_bottom(&self, y: f32) -> Option<f32> {
        let below = self.list.iter().map(|(r, _)| r.bottom()).filter(|&b| b > y);
        below.min_by(f32::total_cmp)
    }

    fn cleared(&self, side: Side, y: f32) -> f32 {
        let matching = self
            .list
            .iter()
            .filter(|(_, s)| side == Side::Both || side == *s);
        matching.map(|(r, _)| r.bottom()).fold(y, f32::max)
    }

    fn bottom(&self) -> f32 {
        self.list
            .iter()
            .map(|(r, _)| r.bottom())
            .fold(f32::MIN, f32::max)
    }
}

/// How much had been placed at some point.
#[derive(Clone, Copy)]
struct Mark {
    items: usize,
    groups: usize,
    anchors: usize,
    text: usize,
    absolute: usize,
}

#[derive(Clone, Copy, Debug)]
struct Measured {
    height: f32,
    /// Of the last line, from the top; the height when there is no text.
    baseline: f32,
}

struct Layouter<'a> {
    boxes: &'a [BoxNode],
    fonts: &'a mut Fonts,
    out: Layout,
    group: u32,
    viewport: (f32, f32),
    /// Boxes that wait for the positioned box around them, with where they would have been.
    absolute: Vec<(BoxId, f32, f32)>,
    measuring: u32,
    measured: HashMap<(BoxId, u32), Measured>,
    /// Set for a box whose text goes on the line of what comes before it.
    joined: bool,
    /// The box whose background is the page's.
    page: Option<BoxId>,
    /// Smallest and largest useful widths of border boxes.
    widths: Vec<Option<(f32, f32)>>,
}

/// Lays out `boxes`, whose last one is the root, for a viewport.
pub(crate) fn layout(boxes: &[BoxNode], fonts: &mut Fonts, viewport: (f32, f32)) -> Layout {
    let mut layouter = Layouter {
        boxes,
        fonts,
        out: Layout::default(),
        group: 0,
        viewport,
        absolute: Vec::new(),
        measuring: 0,
        measured: HashMap::default(),
        joined: false,
        page: None,
        widths: vec![None; boxes.len()],
    };
    layouter.page();
    layouter.out
}

impl Layouter<'_> {
    fn page(&mut self) {
        let root = self.boxes.len() as BoxId - 1;
        let space = Space {
            w: self.viewport.0,
            h: Some(self.viewport.1),
        };
        let (left, w, _) = self.block_width(root, space, false);
        let margin = self.margin(root, TOP, space.w);
        self.page = self.page_box(root);
        let placed = self.place(root, left, margin, w, None, space, &mut Floats::default());
        self.place_absolute(0, Rect::new(0.0, 0.0, space.w, self.viewport.1));
        let whole = margin + placed.height + placed.bottom.used();
        let mut size = (space.w, whole.max(1.0));
        for item in self.out.items.iter().filter(|i| i.group == 0) {
            size.0 = size.0.max(item.rect.right());
            size.1 = size.1.max(item.rect.bottom());
        }
        for group in &self.out.groups {
            if group.parent == 0 && !matches!(group.kind, GroupKind::Fixed) {
                size.1 = size.1.max(group.rect.bottom());
            }
        }
        if let Some(style) = self.page.map(|id| self.style(id).clone()) {
            self.out.background = style.background;
            if style.backdrop.shows() {
                let whole = Rect::new(0.0, 0.0, size.0, size.1.max(self.viewport.1));
                self.push_box(&style, whole, 0);
                let mut item = self.out.items.pop().expect("just pushed");
                if let Look::Box(look) = &mut item.look {
                    let look = Rc::make_mut(look);
                    look.around = Some(Rect::new(left, margin, w, placed.height));
                    look.background = Color::TRANSPARENT;
                    look.border = [(0.0, Color::TRANSPARENT, Stroke::Solid); 4];
                    (look.radius, look.shadows) = (0.0, Rc::new([]));
                }
                self.out.items.insert(0, item);
            }
        }
        (self.out.width, self.out.height) = size;
    }

    /// The style a box is painted with: the page has the background of its root, not the box.
    #[inline(never)]
    fn painted(&self, id: BoxId, style: &Rc<Style>) -> Rc<Style> {
        if self.page != Some(id) {
            return style.clone();
        }
        let mut bare = (**style).clone();
        bare.background = Color::TRANSPARENT;
        bare.backdrop = Rc::default();
        Rc::new(bare)
    }

    /// The page takes its background from the root, or else from its body.
    fn page_box(&self, root: BoxId) -> Option<BoxId> {
        let shows = |id: &BoxId| {
            let style = self.style(*id);
            style.background.a > 0.0 || style.backdrop.shows()
        };
        let body = match &self.node(root).content {
            Content::Blocks(children) => children.iter().find(|&&c| self.node(c).node == BODY),
            _ => None,
        };
        [Some(root), body.copied()]
            .into_iter()
            .flatten()
            .find(shows)
    }

    fn node(&self, id: BoxId) -> &BoxNode {
        &self.boxes[id as usize]
    }

    fn style(&self, id: BoxId) -> &Rc<Style> {
        &self.boxes[id as usize].style
    }

    fn mark(&self) -> Mark {
        Mark {
            items: self.out.items.len(),
            groups: self.out.groups.len(),
            anchors: self.out.anchors.len(),
            text: self.out.text.len(),
            absolute: self.absolute.len(),
        }
    }

    fn take_back(&mut self, mark: Mark) {
        self.out.items.truncate(mark.items);
        self.out.groups.truncate(mark.groups);
        self.out.anchors.truncate(mark.anchors);
        self.out.text.truncate(mark.text);
        self.absolute.truncate(mark.absolute);
    }

    /// Moves everything placed since `mark`.
    fn shift(&mut self, mark: Mark, x: f32, y: f32) {
        if x == 0.0 && y == 0.0 {
            return;
        }
        for item in &mut self.out.items[mark.items..] {
            item.rect.x += x;
            item.rect.y += y;
            if let Look::Text(text) = &mut item.look {
                text.baseline += y;
            }
        }
        for group in &mut self.out.groups[mark.groups..] {
            group.rect.x += x;
            group.rect.y += y;
        }
        for anchor in &mut self.out.anchors[mark.anchors..] {
            anchor.1 += y;
        }
        for (_, left, top) in &mut self.absolute[mark.absolute..] {
            *left += x;
            *top += y;
        }
    }

    /// Starts a new line of the copied text.
    fn separate(&mut self, with: char) {
        if !std::mem::take(&mut self.joined)
            && !self.out.text.is_empty()
            && !self.out.text.ends_with(['\n', with])
        {
            self.out.text.push(with);
        }
    }

    fn padding(style: &Style, w: f32) -> [f32; 4] {
        style.padding.map(|p| p.of(w))
    }

    /// Border and padding of each side.
    fn edges(style: &Style, w: f32) -> [f32; 4] {
        let padding = Self::padding(style, w);
        std::array::from_fn(|i| style.border[i].used() + padding[i])
    }

    fn margin(&self, id: BoxId, side: usize, w: f32) -> f32 {
        self.style(id).margin[side].of(w).unwrap_or(0.0)
    }

    /// `size` as the size of a border box, where `edges` are on both sides of its content.
    fn border_size(style: &Style, size: Size, whole: f32, edges: f32) -> Option<f32> {
        let size = size.of(whole)?;
        Some(if style.border_box {
            size.max(edges)
        } else {
            size.max(0.0) + edges
        })
    }

    fn height_of(style: &Style, size: Size, space: Space, edges: f32) -> Option<f32> {
        if size.has_part() && space.h.is_none() {
            return None;
        }
        Self::border_size(style, size, space.h.unwrap_or(0.0), edges)
    }

    fn clamp_width(&mut self, id: BoxId, w: f32, space: Space) -> f32 {
        let style = self.style(id).clone();
        let edges = Self::edges(&style, space.w);
        let edges = edges[LEFT] + edges[RIGHT];
        let mut w = w;
        if let Some(most) = self.width_for(id, style.max_width, space, edges) {
            w = w.min(most);
        }
        if let Some(least) = self.width_for(id, style.min_width, space, edges) {
            w = w.max(least);
        }
        w.max(edges)
    }

    fn width_for(&mut self, id: BoxId, size: Size, space: Space, edges: f32) -> Option<f32> {
        match size {
            Size::Auto => None,
            Size::Fixed(_) => Self::border_size(&self.style(id).clone(), size, space.w, edges),
            Size::MinContent => Some(self.intrinsic(id).0),
            Size::MaxContent => Some(self.intrinsic(id).1),
            Size::FitContent => Some(self.fit(id, space.w)),
        }
    }

    /// As wide as its content wants, within what is there.
    fn fit(&mut self, id: BoxId, w: f32) -> f32 {
        let margins = self.margin(id, LEFT, w) + self.margin(id, RIGHT, w);
        let (least, most) = self.intrinsic(id);
        most.min((w - margins).max(least))
    }

    /// The width of a border box that doesn't stretch.
    fn shrunk_width(&mut self, id: BoxId, space: Space) -> f32 {
        if let Content::Replaced(_) = self.node(id).content {
            return self.replaced_size(id, space).0;
        }
        let style = self.style(id).clone();
        let edges = Self::edges(&style, space.w);
        let own = self.width_for(id, style.width, space, edges[LEFT] + edges[RIGHT]);
        let w = own.unwrap_or_else(|| self.fit(id, space.w));
        self.clamp_width(id, w, space)
    }

    /// Left margin, border box width and right margin of a block in `space`.
    fn block_width(&mut self, id: BoxId, space: Space, centered: bool) -> (f32, f32, f32) {
        let style = self.style(id).clone();
        let margin = |side: usize| style.margin[side].of(space.w);
        let (left, right) = (margin(LEFT), margin(RIGHT));
        let taken = left.unwrap_or(0.0) + right.unwrap_or(0.0);
        let shrinks = matches!(self.node(id).content, Content::Replaced(_))
            || style.display == Display::Table;
        let edges = Self::edges(&style, space.w);
        let own = self.width_for(id, style.width, space, edges[LEFT] + edges[RIGHT]);
        let w = if shrinks {
            self.shrunk_width(id, space)
        } else {
            self.clamp_width(id, own.unwrap_or(space.w - taken), space)
        };
        let free = (space.w - taken - w).max(0.0);
        match (left, right) {
            (None, None) => (free / 2.0, w, free / 2.0),
            (None, Some(right)) => (free, w, right),
            (Some(left), None) => (left, w, free),
            (Some(left), Some(right)) => match style.align {
                _ if !centered => (left, w, right),
                TextAlign::Center => (left + free / 2.0, w, right),
                TextAlign::Right => (left + free, w, right),
                _ => (left, w, right),
            },
        }
    }

    /// The border box of an image or another box with a size of its own.
    fn replaced_size(&mut self, id: BoxId, space: Space) -> (f32, f32) {
        let style = self.style(id).clone();
        let edges = Self::edges(&style, space.w);
        let (across, down) = (edges[LEFT] + edges[RIGHT], edges[TOP] + edges[BOTTOM]);
        let boxes = self.boxes;
        let Content::Replaced(replaced) = &boxes[id as usize].content else {
            return (across, down);
        };
        let natural = replaced.size.unwrap_or((0.0, 0.0));
        let ratio = style
            .ratio
            .unwrap_or(natural.0 / natural.1.max(1e-3))
            .max(1e-3);
        let w = Self::border_size(&style, style.width, space.w, across);
        let h = Self::height_of(&style, style.height, space, down);
        let from_height = |h: f32| (h - down) * ratio + across;
        let from_width = |w: f32| (w - across) / ratio + down;
        let wanted = match (w, h) {
            (Some(w), _) => w,
            (None, Some(h)) => from_height(h),
            (None, None) if replaced.fills && space.w < WIDEST => space.w,
            (None, None) => natural.0 + across,
        };
        let used = self.clamp_width(id, wanted, space);
        let mut height = match h {
            Some(h) => h,
            None if replaced.size.is_none() && style.ratio.is_none() => down,
            None => from_width(used),
        };
        let most = Self::height_of(&style, style.max_height, space, down);
        let least = Self::height_of(&style, style.min_height, space, down);
        if let Some(most) = most.filter(|&m| m < height) {
            height = most;
            if w.is_none() {
                return (from_height(height), height);
            }
        }
        (used, height.max(least.unwrap_or(0.0)))
    }

    /// The smallest and largest useful width of a border box, whatever is around it.
    fn intrinsic(&mut self, id: BoxId) -> (f32, f32) {
        if let Some(widths) = self.widths[id as usize] {
            return widths;
        }
        let style = self.style(id).clone();
        let edges = Self::edges(&style, 0.0);
        let edges = edges[LEFT] + edges[RIGHT];
        let boxes = self.boxes;
        let own = match (&boxes[id as usize].content, style.width.absolute()) {
            (_, Some(_)) if style.display != Display::Table => {
                let w = Self::border_size(&style, style.width, 0.0, edges).unwrap_or(0.0);
                (w, w)
            }
            (Content::Replaced(replaced), _) => {
                let space = Space { w: WIDEST, h: None };
                let flexible = style.width.has_part() || style.max_width.has_part();
                let most = match replaced.size {
                    Some((width, _)) if style.width.has_part() => width + edges,
                    _ => self.replaced_size(id, space).0,
                };
                (if flexible { 0.0 } else { most }, most)
            }
            (Content::Lines(children), _) => self.lines_intrinsic(children),
            (Content::Blocks(children), _) => match style.display {
                Display::Flex => self.flex_intrinsic(&style, children),
                Display::Grid => self.grid_intrinsic(&style, children),
                Display::Table => self.table_intrinsic(id),
                _ => self.blocks_intrinsic(children),
            },
            _ => (0.0, 0.0),
        };
        let has_own = style.width.absolute().is_some() && style.display != Display::Table;
        let replaced = matches!(boxes[id as usize].content, Content::Replaced(_));
        let add = if has_own || replaced { 0.0 } else { edges };
        let (mut least, mut most) = (own.0 + add, own.1 + add);
        if style.max_width.absolute().is_some()
            && let Some(limit) = Self::border_size(&style, style.max_width, 0.0, edges)
        {
            (least, most) = (least.min(limit), most.min(limit));
        }
        if style.min_width.absolute().is_some()
            && let Some(limit) = Self::border_size(&style, style.min_width, 0.0, edges)
        {
            (least, most) = (least.max(limit), most.max(limit));
        }
        let widths = (least, most.max(least));
        self.widths[id as usize] = Some(widths);
        widths
    }

    fn outer_intrinsic(&mut self, id: BoxId) -> (f32, f32) {
        let margins = self.margin(id, LEFT, 0.0) + self.margin(id, RIGHT, 0.0);
        let (least, most) = self.intrinsic(id);
        ((least + margins).max(0.0), (most + margins).max(0.0))
    }

    fn blocks_intrinsic(&mut self, children: &[BoxId]) -> (f32, f32) {
        let (mut least, mut most, mut floating) = (0f32, 0f32, 0f32);
        for &child in children {
            let style = self.style(child).clone();
            if style.leaves_flow() {
                continue;
            }
            let widths = self.outer_intrinsic(child);
            least = least.max(widths.0);
            if style.floats() {
                floating += widths.1;
                most = most.max(floating);
            } else {
                floating = 0.0;
                most = most.max(widths.1);
            }
        }
        (least, most)
    }

    /// The height of `id` as a border box of width `w`, and where its last line is.
    fn measure(&mut self, id: BoxId, w: f32, space: Space) -> Measured {
        let key = (id, w.to_bits());
        if let Some(&measured) = self.measured.get(&key) {
            return measured;
        }
        let mark = self.mark();
        let joined = self.joined;
        self.measuring += 1;
        let height = self
            .place(id, 0.0, 0.0, w, None, space, &mut Floats::default())
            .height;
        self.measuring -= 1;
        self.joined = joined;
        let mut lines = self.out.items[mark.items..].iter().rev();
        let baseline = lines.find_map(|item| match &item.look {
            Look::Text(text) => Some(text.baseline),
            _ => None,
        });
        let clips = self.style(id).overflow.1 != Overflow::Visible;
        let measured = Measured {
            height,
            baseline: baseline.filter(|_| !clips).unwrap_or(height),
        };
        self.take_back(mark);
        self.measured.insert(key, measured);
        measured
    }

    /// Whether the box keeps floats and margins to itself.
    fn is_root(&self, id: BoxId) -> bool {
        let style = self.style(id);
        style.display != Display::Flow
            || style.floats()
            || style.leaves_flow()
            || (style.overflow.0 != Overflow::Visible && !is_page(self.node(id).node))
            || id as usize == self.boxes.len() - 1
    }

    fn joins_top(&self, id: BoxId, w: f32) -> bool {
        !self.is_root(id) && Self::edges(self.style(id), w)[TOP] == 0.0
    }

    /// The margin above a block, with those of the first blocks in it that touch its top.
    fn top_margin(&self, id: BoxId, w: f32) -> Margin {
        let mut margin = Margin::of(self.margin(id, TOP, w));
        if self.joins_top(id, w)
            && let Content::Blocks(children) = &self.node(id).content
        {
            for &child in children {
                let style = self.style(child);
                if style.leaves_flow() || style.floats() {
                    continue;
                }
                if style.clear == Side::None {
                    margin = margin.with(self.top_margin(child, w));
                }
                break;
            }
        }
        margin
    }

    /// Places the border box of `id`, `w` wide with its top left at `x`, `y`. `forced` sets its
    /// height; `floats` are those around it, which it ignores when it keeps its own.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        id: BoxId,
        x: f32,
        y: f32,
        w: f32,
        forced: Option<f32>,
        space: Space,
        floats: &mut Floats,
    ) -> Placed {
        let style = self.style(id).clone();
        let mark = self.mark();
        let group = self.group;
        let edges = Self::edges(&style, space.w);
        let (across, down) = (edges[LEFT] + edges[RIGHT], edges[TOP] + edges[BOTTOM]);
        let boxes = self.boxes;
        let node = &boxes[id as usize];
        if node.anchor {
            self.out.anchors.push((node.node, y));
        }
        if let Content::Replaced(_) = node.content {
            let height = forced.unwrap_or_else(|| self.replaced_size(id, space).1);
            self.place_replaced(id, Rect::new(x, y, w, height), edges);
            self.fade(mark, style.opacity);
            self.move_relative(&style, mark, space);
            return Placed {
                height,
                bottom: Margin::of(self.margin(id, BOTTOM, space.w)),
            };
        }
        let painted = self.painted(id, &style);
        let look = ((painted.has_look() || node.link != 0) && style.visible).then(|| {
            self.push_box(&painted, Rect::new(x, y, w, 0.0), node.link);
            self.out.items.len() - 1
        });
        let clips = !is_page(self.node(id).node)
            && (style.overflow.0 != Overflow::Visible || style.overflow.1 != Overflow::Visible);
        if clips {
            self.out.groups.push(Group {
                parent: self.group,
                rect: Rect::default(),
                radius: 0.0,
                kind: GroupKind::Clip,
            });
            self.group = self.out.groups.len() as u32;
        }
        let marker = self.start_marker(id);

        let own = forced.or_else(|| {
            let own = Self::height_of(&style, style.height, space, down);
            let from_ratio = || style.ratio.map(|r| (w - across).max(0.0) / r + down);
            own.or_else(from_ratio)
        });
        let limit = |size: Size| Self::height_of(&style, size, space, down);
        let (least, most) = (limit(style.min_height), limit(style.max_height));
        let clamp = |h: f32| h.min(most.unwrap_or(f32::MAX)).max(least.unwrap_or(0.0));
        let own = own.map(|h| if forced.is_some() { h } else { clamp(h) });

        let area = (x + edges[LEFT], y + edges[TOP], (w - across).max(0.0));
        let inner = Space {
            w: area.2,
            h: own.map(|h| (h - down).max(0.0)),
        };
        let root = self.is_root(id);
        let mut own_floats = Floats::default();
        let around = if root { &mut own_floats } else { floats };
        let content = self.content(id, &style, area, inner, around);
        let mut content_height = content.height;
        let mut bottom = content.bottom;
        let joins_bottom = !root && edges[BOTTOM] == 0.0 && own.is_none() && least.is_none();
        if !joins_bottom {
            content_height += bottom.used();
            bottom = Margin::default();
        }
        if root && !own_floats.list.is_empty() {
            content_height = content_height.max(own_floats.bottom() - area.1);
        }
        let height = own.unwrap_or_else(|| clamp(content_height + down)).max(0.0);

        self.finish_marker(marker, mark, area.0, area.1);
        if let Some(look) = look {
            self.out.items[look].rect.height = height;
        }
        if clips {
            self.finish_group(
                &style,
                mark,
                Rect::new(x, y, w, height),
                (area.1, content_height),
            );
        }
        if style.position != Position::Static {
            let borders = style.border.map(|b| b.used());
            let inside = Rect::new(
                x + borders[LEFT],
                y + borders[TOP],
                (w - borders[LEFT] - borders[RIGHT]).max(0.0),
                (height - borders[TOP] - borders[BOTTOM]).max(0.0),
            );
            self.place_absolute(mark.absolute, inside);
        }
        self.group = group;
        self.fade(mark, style.opacity);
        self.move_relative(&style, mark, space);
        Placed {
            height,
            bottom: bottom.with(Margin::of(self.margin(id, BOTTOM, space.w))),
        }
    }

    fn content(
        &mut self,
        id: BoxId,
        style: &Rc<Style>,
        (x, y, w): (f32, f32, f32),
        space: Space,
        floats: &mut Floats,
    ) -> Placed {
        let boxes = self.boxes;
        let only = |height: f32| Placed {
            height,
            bottom: Margin::default(),
        };
        match &boxes[id as usize].content {
            Content::Lines(children) => {
                self.separate('\n');
                only(self.lines(children, style, (x, y, w), space, floats))
            }
            Content::Blocks(children) => match style.display {
                Display::Flex => only(self.flex(style, children, (x, y, w), space)),
                Display::Grid => only(self.grid(style, children, (x, y, w), space)),
                Display::Table => only(self.table(id, (x, y, w), space)),
                _ => self.blocks(id, children, (x, y, w), space, floats),
            },
            _ => only(0.0),
        }
    }

    /// Places blocks below each other.
    fn blocks(
        &mut self,
        id: BoxId,
        children: &[BoxId],
        (x, y, w): (f32, f32, f32),
        space: Space,
        floats: &mut Floats,
    ) -> Placed {
        let centered = self.style(id).align_blocks;
        let mut cursor = y;
        let mut pending = Margin::default();
        let mut at_top = self.joins_top(id, w);
        for &child in children {
            let style = self.style(child).clone();
            if style.leaves_flow() {
                self.absolute.push((child, x, cursor + pending.used()));
                continue;
            }
            if style.floats() {
                self.place_float(child, cursor + pending.used(), (x, w), space, floats);
                continue;
            }
            let margin = self.top_margin(child, w);
            let mut top = if at_top {
                cursor
            } else {
                cursor + pending.with(margin).used()
            };
            let cleared = match style.clear {
                Side::None => top,
                side => floats.cleared(side, top),
            };
            let moved = cleared > top;
            top = cleared;
            let (mut left, mut width, _) = self.block_width(child, space, centered);
            if self.is_root(child) && !floats.list.is_empty() {
                let (from, to) = floats.band(top, 1.0, x, w);
                if to - from < width {
                    let fits = style.width == Size::Auto || width <= to - from;
                    if fits && to - from >= self.intrinsic(child).0 {
                        width = width.min(to - from);
                    } else {
                        top = floats.cleared(Side::Both, top);
                    }
                }
                let (from, _) = floats.band(top, 1.0, x, w);
                left = left.max(from - x);
            }
            let placed = self.place(child, x + left, top, width, None, space, floats);
            if placed.height == 0.0 && !moved && self.passes_margins(child, w) {
                pending = if at_top {
                    Margin::default()
                } else {
                    pending.with(margin).with(placed.bottom)
                };
                continue;
            }
            at_top = false;
            cursor = top + placed.height;
            pending = placed.bottom;
        }
        Placed {
            height: cursor - y,
            bottom: pending,
        }
    }

    /// Whether the margins above and below an empty block are one.
    fn passes_margins(&self, id: BoxId, w: f32) -> bool {
        let edges = Self::edges(self.style(id), w);
        !self.is_root(id) && edges[TOP] == 0.0 && edges[BOTTOM] == 0.0
    }

    fn place_float(
        &mut self,
        id: BoxId,
        y: f32,
        (x, w): (f32, f32),
        space: Space,
        floats: &mut Floats,
    ) {
        let style = self.style(id).clone();
        let width = self.shrunk_width(id, space);
        let margin = [TOP, RIGHT, BOTTOM, LEFT].map(|side| self.margin(id, side, space.w));
        let outer = width + margin[LEFT] + margin[RIGHT];
        let mut y = floats.cleared(style.clear, y);
        if style.clear == Side::None {
            // No float goes above one that came before it.
            y = floats.list.last().map_or(y, |(r, _)| y.max(r.y));
        }
        let (mut from, mut to) = floats.band(y, 1.0, x, w);
        while to - from < outer {
            let Some(next) = floats.next_bottom(y) else {
                break;
            };
            y = next;
            (from, to) = floats.band(y, 1.0, x, w);
        }
        let left = if style.float == Side::Left {
            from
        } else {
            to - outer
        };
        let mut inner = Floats::default();
        let placed = self.place(
            id,
            left + margin[LEFT],
            y + margin[TOP],
            width,
            None,
            space,
            &mut inner,
        );
        let height = (placed.height + margin[TOP] + margin[BOTTOM]).max(0.0);
        let rect = Rect::new(left, y, outer.max(0.0), height);
        floats.list.push((rect, style.float));
    }

    /// Places the boxes that waited since `from` for a positioned box to be placed at `around`.
    fn place_absolute(&mut self, from: usize, around: Rect) {
        let waiting = self.absolute.split_off(from.min(self.absolute.len()));
        if self.measuring > 0 {
            return;
        }
        for (id, x, y) in waiting {
            let style = self.style(id).clone();
            let fixed = style.position == Position::Fixed;
            let (around, group) = if fixed {
                let page = Rect::new(0.0, 0.0, self.viewport.0, self.viewport.1);
                self.out.groups.push(Group {
                    parent: 0,
                    rect: page,
                    radius: 0.0,
                    kind: GroupKind::Fixed,
                });
                let fixed = self.out.groups.len() as u32;
                (page, std::mem::replace(&mut self.group, fixed))
            } else {
                (around, self.group)
            };
            let inset = [
                style.inset[TOP].of(around.height),
                style.inset[RIGHT].of(around.width),
                style.inset[BOTTOM].of(around.height),
                style.inset[LEFT].of(around.width),
            ];
            let margin = [TOP, RIGHT, BOTTOM, LEFT].map(|side| self.margin(id, side, around.width));
            let space = Space {
                w: around.width,
                h: Some(around.height),
            };
            let between = |start: Option<f32>, end: Option<f32>, whole: f32, margins: f32| {
                Some((whole - start? - end? - margins).max(0.0))
            };
            let across = margin[LEFT] + margin[RIGHT];
            let stretched = between(inset[LEFT], inset[RIGHT], around.width, across)
                .filter(|_| style.width == Size::Auto);
            let replaced = matches!(self.node(id).content, Content::Replaced(_));
            let w = match stretched.filter(|_| !replaced) {
                Some(w) => self.clamp_width(id, w, space),
                None => self.shrunk_width(id, space),
            };
            let down = margin[TOP] + margin[BOTTOM];
            let forced = between(inset[TOP], inset[BOTTOM], around.height, down)
                .filter(|_| style.height == Size::Auto && !replaced);
            let mut left = match (inset[LEFT], inset[RIGHT]) {
                (Some(left), _) => around.x + left,
                (None, Some(right)) => around.right() - right - w - across,
                (None, None) => x,
            };
            let auto = style.margin[LEFT] == Size::Auto && style.margin[RIGHT] == Size::Auto;
            if auto && let Some(room) = between(inset[LEFT], inset[RIGHT], around.width, 0.0) {
                left += ((room - w) / 2.0).max(0.0);
            }
            let top = match (inset[TOP], inset[BOTTOM]) {
                (Some(top), _) => around.y + top,
                (None, Some(bottom)) => {
                    let height = forced.unwrap_or_else(|| self.measure(id, w, space).height);
                    around.bottom() - bottom - height - down
                }
                (None, None) => y,
            };
            let mut floats = Floats::default();
            let (left, top) = (left + margin[LEFT], top + margin[TOP]);
            self.place(id, left, top, w, forced, space, &mut floats);
            self.group = group;
        }
    }

    fn move_relative(&mut self, style: &Style, mark: Mark, space: Space) {
        if style.position != Position::Relative {
            return;
        }
        let inset = |side: usize, whole: f32| style.inset[side].of(whole);
        let x = inset(LEFT, space.w).or(inset(RIGHT, space.w).map(|v| -v));
        let whole = space.h.unwrap_or(0.0);
        let y = inset(TOP, whole).or(inset(BOTTOM, whole).map(|v| -v));
        self.shift(mark, x.unwrap_or(0.0), y.unwrap_or(0.0));
    }

    fn fade(&mut self, mark: Mark, opacity: f32) {
        if opacity < 1.0 {
            for item in &mut self.out.items[mark.items..] {
                item.opacity *= opacity;
            }
        }
    }

    fn push(&mut self, rect: Rect, link: u32, look: Look) {
        self.out.items.push(Item {
            rect,
            group: self.group,
            link,
            opacity: 1.0,
            look,
        });
    }

    fn push_box(&mut self, style: &Style, rect: Rect, link: u32) {
        let border = style.border.map(|b| {
            let color = b.color.unwrap_or(style.color);
            (b.used(), color, b.stroke.unwrap_or(Stroke::Solid))
        });
        let look = BoxLook {
            background: style.background,
            backdrop: style.backdrop.clone(),
            around: None,
            padding: Self::padding(style, rect.width),
            border,
            radius: radius(style, rect.width),
            shadows: style.shadows.clone(),
        };
        self.push(rect, link, Look::Box(Rc::new(look)));
    }

    fn place_replaced(&mut self, id: BoxId, rect: Rect, edges: [f32; 4]) {
        let node = self.node(id);
        let (style, link) = (node.style.clone(), node.link);
        if !style.visible {
            return;
        }
        let image = match &node.content {
            Content::Replaced(replaced) => replaced.image,
            _ => None,
        };
        if style.has_look() {
            self.push_box(&style, rect, link);
        }
        if let Some(index) = image {
            let inside = Rect::new(
                rect.x + edges[LEFT],
                rect.y + edges[TOP],
                (rect.width - edges[LEFT] - edges[RIGHT]).max(0.0),
                (rect.height - edges[TOP] - edges[BOTTOM]).max(0.0),
            );
            let radius = (radius(&style, rect.width) - edges[TOP]).max(0.0);
            self.push(inside, link, Look::Image { index, radius });
        }
    }

    /// Settles what the group opened last clips and scrolls, once the size of its box is known.
    fn finish_group(
        &mut self,
        style: &Style,
        mark: Mark,
        rect: Rect,
        (top, content_height): (f32, f32),
    ) {
        let index = self.group as usize - 1;
        let borders = style.border.map(|b| b.used());
        let clip = Rect::new(
            rect.x + borders[LEFT],
            rect.y + borders[TOP],
            (rect.width - borders[LEFT] - borders[RIGHT]).max(0.0),
            (rect.height - borders[TOP] - borders[BOTTOM]).max(0.0),
        );
        let mut far = (0f32, top + content_height);
        for item in &self.out.items[mark.items..] {
            if item.group == self.group {
                far.0 = far.0.max(item.rect.right());
                far.1 = far.1.max(item.rect.bottom());
            }
        }
        let padding = Self::padding(style, rect.width);
        let scrolls = [style.overflow.0, style.overflow.1].contains(&Overflow::Scroll);
        let content = (
            (far.0 + padding[RIGHT] - clip.x).max(clip.width),
            (far.1 + padding[BOTTOM] - clip.y).max(clip.height),
        );
        let overflows = content.0 > clip.width + 0.5 || content.1 > clip.height + 0.5;
        let group = &mut self.out.groups[index];
        group.rect = clip;
        group.radius = (radius(style, rect.width) - borders[TOP]).max(0.0);
        if scrolls && overflows {
            group.kind = GroupKind::Scroll(content.0, content.1);
        }
    }

    /// Reserves the place of a list marker in front of its item's text.
    fn start_marker(&mut self, id: BoxId) -> Option<usize> {
        let marker = self.node(id).marker.clone()?;
        let style = self.style(id).clone();
        if !style.visible {
            return None;
        }
        self.separate('\n');
        let index = self.out.items.len();
        match marker {
            Marker::Text(text) => {
                let face = self.fonts.face(&style.families, style.weight, style.italic);
                let width = self.fonts.width(face, style.font_size, 0.0, &text);
                let start = self.out.text.len();
                self.out.text.push_str(&text);
                self.out.text.push(' ');
                let look = TextLook {
                    start,
                    end: start + text.len(),
                    face,
                    size: style.font_size,
                    color: style.color,
                    baseline: 0.0,
                    spacing: 0.0,
                    word_spacing: 0.0,
                    decoration: Decoration::default(),
                    decoration_color: style.color,
                };
                self.push(
                    Rect::new(0.0, 0.0, width, style.font_size),
                    0,
                    Look::Text(look),
                );
            }
            Marker::Bullet(shape) => {
                let size = (style.font_size * 0.35).round();
                let ring = shape == ListStyle::Circle;
                let line = (if ring { 1.0 } else { 0.0 }, style.color, Stroke::Solid);
                let look = BoxLook {
                    background: if ring {
                        Color::TRANSPARENT
                    } else {
                        style.color
                    },
                    backdrop: Rc::default(),
                    around: None,
                    padding: [0.0; 4],
                    border: [line; 4],
                    radius: if shape == ListStyle::Square {
                        0.0
                    } else {
                        size / 2.0
                    },
                    shadows: Rc::new([]),
                };
                self.push(Rect::new(0.0, 0.0, size, size), 0, Look::Box(Rc::new(look)));
            }
        }
        self.joined = true;
        Some(index)
    }

    /// Puts the marker left of the item, on its first line.
    fn finish_marker(&mut self, marker: Option<usize>, mark: Mark, x: f32, y: f32) {
        let Some(index) = marker else { return };
        let size = self.out.items[index].rect;
        let first =
            self.out.items[mark.items..]
                .iter()
                .enumerate()
                .find_map(|(i, item)| match &item.look {
                    Look::Text(text) if mark.items + i != index => Some((text.baseline, text.size)),
                    _ => None,
                });
        let item = &mut self.out.items[index];
        match &mut item.look {
            Look::Text(text) => {
                text.baseline = first.map_or(y + text.size, |f| f.0);
                item.rect = Rect::new(
                    x - size.width - text.size * 0.4,
                    text.baseline - text.size,
                    size.width,
                    text.size * 1.2,
                );
            }
            _ => {
                let em = size.width / 0.35;
                let (baseline, text) = first.unwrap_or((y + em, em));
                item.rect.x = x - size.width - text * 0.5;
                item.rect.y = (baseline - text * 0.32 - size.height / 2.0).round();
            }
        }
    }
}

fn radius(style: &Style, width: f32) -> f32 {
    style.radius.of(width).max(0.0)
}

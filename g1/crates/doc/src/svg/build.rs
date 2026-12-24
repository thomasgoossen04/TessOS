//! Elements into a `Drawing`. Styles are computed on the way down rather than taken from the tree,
//! since what `<use>` shows inherits from the place that uses it.

use std::rc::Rc;
use std::sync::Arc;

use g1_ui::{Color, Point, Rect};

use crate::css::value::{Units, length, number};
use crate::html::{Element, NodeId};
use crate::image::Picture;
use crate::style::{Cascade, Fill, Style};

use super::path::{Matrix, Pen, Scanner, Step, ellipse, flatten, parse, rectangle, transform};
use super::raster::{Run, Spread};
use super::{
    Aspect, Drawing, GradientPaint, Group, Mask, Node, Paint, PaintSource, Pattern, Shape, View,
    bounds,
};

const MOST_NODES: u32 = 200_000;
const DEEPEST: u32 = 160;
/// How deep patterns, masks and the like may be inside each other.
const MOST_NESTED: u32 = 4;

pub(super) struct Builder<'a, 'b> {
    pub(super) cascade: &'a mut Cascade<'b>,
    /// What percentages are of.
    pub(super) viewport: (f32, f32),
    pub(super) left: u32,
    depth: u32,
    nested: u32,
    /// Inside a `<clipPath>` only the shapes count, whatever they are filled with.
    clipping: bool,
}

/// The drawing of the `<svg>` element `id`, whose style is given.
pub(crate) fn build(cascade: &mut Cascade, id: NodeId, style: &Rc<Style>) -> Option<Drawing> {
    let element = cascade.dom.element(id)?;
    let view = view_of(element);
    let mut builder = Builder {
        cascade,
        viewport: (300.0, 150.0),
        left: MOST_NODES,
        depth: 0,
        nested: 0,
        clipping: false,
    };
    let side = |name: &str| {
        let text = element.attribute(name).filter(|t| !t.contains('%'))?;
        Some(builder.length(text, style, 0.0)?.max(0.0))
    };
    let (width, height) = (side("width"), side("height"));
    let shape = view.map(|v| v.rect.width / v.rect.height);
    let (size, fills) = match (width, height, shape) {
        (Some(w), Some(h), _) => ((w, h), false),
        (Some(w), None, Some(shape)) => ((w, w / shape), false),
        (None, Some(h), Some(shape)) => ((h * shape, h), false),
        (None, None, Some(_)) => {
            let rect = view.map(|v| v.rect)?;
            ((rect.width, rect.height), true)
        }
        (w, h, None) => ((w.unwrap_or(300.0), h.unwrap_or(150.0)), false),
    };
    builder.viewport = view.map_or(size, |v| (v.rect.width, v.rect.height));
    let mut nodes = Vec::new();
    builder.children(id, style, Matrix::IDENTITY, &mut nodes);
    Some(Drawing {
        size,
        fills,
        view,
        nodes,
    })
}

/// The `viewBox` with its `preserveAspectRatio`, when it shows anything.
fn view_of(element: &Element) -> Option<View> {
    let numbers = Scanner::new(element.attribute("viewbox")?).all();
    let &[x, y, w, h] = numbers.as_slice() else {
        return None;
    };
    (w > 0.0 && h > 0.0).then_some(View {
        rect: Rect::new(x, y, w, h),
        aspect: aspect_of(element),
    })
}

fn aspect_of(element: &Element) -> Aspect {
    let text = element.attribute("preserveaspectratio").unwrap_or("");
    let mut words = text.split_ascii_whitespace().filter(|w| *w != "defer");
    let Some(align) = words.next() else {
        return Aspect::default();
    };
    let part = |low: &str, high: &str| {
        if align.contains(low) {
            0.0
        } else if align.contains(high) {
            1.0
        } else {
            0.5
        }
    };
    Aspect {
        align: (align != "none").then(|| (part("xMin", "xMax"), part("YMin", "YMax"))),
        slice: words.next() == Some("slice"),
    }
}

fn color_of(fill: &Fill, style: &Style) -> Option<Color> {
    match fill {
        Fill::None => None,
        Fill::Current => Some(style.color),
        Fill::Color(color) => Some(*color),
        Fill::Url(_, fallback) => *fallback,
    }
}

fn address(element: &Element) -> Option<&str> {
    let address = element
        .attribute("href")
        .or(element.attribute("xlink:href"))?;
    address.trim().strip_prefix('#')
}

impl Builder<'_, '_> {
    fn element(&self, id: NodeId) -> Option<&'_ Element> {
        self.cascade.dom.element(id)
    }

    /// The element with this `id`, when it is one of `tags`.
    fn named(&mut self, name: &str, tags: &[&str]) -> Option<NodeId> {
        let id = self.cascade.named(name)?;
        (tags.is_empty() || tags.contains(&self.cascade.dom.tag(id))).then_some(id)
    }

    fn child_ids(&self, id: NodeId) -> Vec<NodeId> {
        let dom = self.cascade.dom;
        let children = dom.children(id);
        children.filter(|&c| dom.element(c).is_some()).collect()
    }

    /// Pixels in the drawing's own units; `whole` is what percentages are of.
    pub(super) fn length(&self, text: &str, style: &Style, whole: f32) -> Option<f32> {
        let units = Units {
            em: style.font_size,
            rem: self.cascade.rem,
            ch: style.font_size * 0.5,
            viewport: self.cascade.viewport,
        };
        let text = text.trim();
        number(text, &units).or_else(|| Some(length(text, &units)?.of(whole)))
    }

    /// The size percentages are of when they are of neither width nor height.
    fn diagonal(&self) -> f32 {
        let (w, h) = self.viewport;
        ((w * w + h * h) / 2.0).sqrt()
    }

    fn whole(&self, name: &str) -> f32 {
        match name {
            "x" | "x1" | "x2" | "cx" | "rx" | "fx" | "width" | "dx" => self.viewport.0,
            "y" | "y1" | "y2" | "cy" | "ry" | "fy" | "height" | "dy" => self.viewport.1,
            _ => self.diagonal(),
        }
    }

    fn attribute(&self, element: &Element, name: &str, style: &Style) -> Option<f32> {
        self.length(element.attribute(name)?, style, self.whole(name))
    }

    fn children(&mut self, id: NodeId, style: &Rc<Style>, at: Matrix, out: &mut Vec<Node>) {
        for child in self.child_ids(id) {
            self.add(child, style, at, out);
        }
    }

    /// Adds what the element `id` in one with the style `parent` draws.
    fn add(&mut self, id: NodeId, parent: &Rc<Style>, at: Matrix, out: &mut Vec<Node>) {
        if self.left == 0 || self.depth >= DEEPEST {
            return;
        }
        self.left -= 1;
        self.depth += 1;
        self.add_element(id, parent, at, out);
        self.depth -= 1;
    }

    fn add_element(&mut self, id: NodeId, parent: &Rc<Style>, at: Matrix, out: &mut Vec<Node>) {
        let dom = self.cascade.dom;
        let Some(element) = dom.element(id) else {
            return;
        };
        let tag = element.tag.as_str();
        let drawn = matches!(
            tag,
            "g" | "a"
                | "svg"
                | "switch"
                | "use"
                | "image"
                | "text"
                | "path"
                | "rect"
                | "circle"
                | "ellipse"
                | "line"
                | "polyline"
                | "polygon"
        );
        if !drawn {
            return;
        }
        let style = self.cascade.drawn(id, parent);
        if style.display == crate::style::Display::None {
            return;
        }
        let own = style.effects.transform.as_deref();
        let own = own.or(element.attribute("transform")).map(transform);
        let at = own.map_or(at, |own| at.after(&own));
        let mut nodes = Vec::new();
        match tag {
            "g" | "a" => self.children(id, &style, at, &mut nodes),
            "switch" => {
                let children = self.child_ids(id);
                let first = children
                    .into_iter()
                    .find(|&c| dom.tag(c) != "foreignobject");
                if let Some(first) = first {
                    self.add(first, &style, at, &mut nodes);
                }
            }
            "svg" => self.inner(id, id, &style, at, &mut nodes),
            "use" => self.used(id, &style, at, &mut nodes),
            "image" => self.image(id, &style, at, &mut nodes),
            "text" => self.text(id, &style, at, &mut nodes),
            _ => {
                let steps = self.steps(element, &style);
                self.shape(steps, &style, at, &mut nodes);
                if matches!(tag, "path" | "line" | "polyline" | "polygon") {
                    self.markers(element, &style, at, &mut nodes);
                }
            }
        }
        self.finish(&style, at, nodes, out);
    }

    /// Adds `nodes` to `out`, faded and cut off as the element's style asks.
    fn finish(&mut self, style: &Rc<Style>, at: Matrix, mut nodes: Vec<Node>, out: &mut Vec<Node>) {
        if nodes.is_empty() {
            return;
        }
        let effects = style.effects.clone();
        let mut group = Group {
            opacity: style.opacity,
            ..Group::default()
        };
        if let Some(name) = &effects.clip
            && let Some(clip) = self.named(name, &["clippath"])
        {
            let around = bounds_of(&nodes, &at);
            group.clips.extend(self.clip(clip, style, at, around));
        }
        if let Some(name) = &effects.mask
            && let Some(mask) = self.named(name, &["mask"])
        {
            let around = bounds_of(&nodes, &at);
            group.mask = self.mask(mask, style, at, around);
        }
        if group.clips.is_empty() && group.mask.is_none() {
            if group.opacity >= 1.0 {
                out.append(&mut nodes);
                return;
            }
            if let [Node::Shape(shape)] = nodes.as_mut_slice()
                && (shape.fill.is_none() || shape.stroke.is_none())
            {
                let paints = shape.fill.iter_mut();
                let paints = paints.chain(shape.stroke.iter_mut().map(|s| &mut s.1));
                paints.for_each(|p| p.opacity *= group.opacity);
                out.append(&mut nodes);
                return;
            }
        }
        group.nodes = nodes;
        out.push(Node::Group(group));
    }

    /// The contents of an `<svg>` or `<symbol>`, placed as `by` asks.
    fn inner(
        &mut self,
        id: NodeId,
        by: NodeId,
        style: &Rc<Style>,
        at: Matrix,
        out: &mut Vec<Node>,
    ) {
        let dom = self.cascade.dom;
        let (Some(element), Some(place)) = (dom.element(id), dom.element(by)) else {
            return;
        };
        let get = |name: &str| self.attribute(place, name, style);
        let own = |name: &str| self.attribute(element, name, style);
        let (x, y) = (get("x").unwrap_or(0.0), get("y").unwrap_or(0.0));
        let size = (
            get("width").or(own("width")).unwrap_or(self.viewport.0),
            get("height").or(own("height")).unwrap_or(self.viewport.1),
        );
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return;
        }
        let at = at.after(&Matrix::place(x, y, 1.0, 1.0));
        let view = view_of(element);
        let inside = view.map_or(at, |view| at.after(&view.fit(size)));
        let before = self.viewport;
        self.viewport = view.map_or(size, |v| (v.rect.width, v.rect.height));
        let mut nodes = Vec::new();
        self.children(id, style, inside, &mut nodes);
        self.viewport = before;
        let slices = view.is_some_and(|v| v.aspect.slice);
        if element.tag == "svg" && by == id || slices {
            out.push(Node::Group(Group {
                opacity: 1.0,
                clips: vec![vec![plain(
                    rectangle(0.0, 0.0, size.0, size.1, (0.0, 0.0)),
                    at,
                )]],
                mask: None,
                nodes,
            }));
        } else {
            out.append(&mut nodes);
        }
    }

    fn used(&mut self, id: NodeId, style: &Rc<Style>, at: Matrix, out: &mut Vec<Node>) {
        let dom = self.cascade.dom;
        let Some(element) = dom.element(id) else {
            return;
        };
        let Some(target) = address(element).and_then(|name| self.named(name, &[])) else {
            return;
        };
        if matches!(dom.tag(target), "symbol" | "svg") {
            let own = self.cascade.drawn(target, style);
            self.inner(target, id, &own, at, out);
            return;
        }
        let get = |name: &str| self.attribute(element, name, style).unwrap_or(0.0);
        let at = at.after(&Matrix::place(get("x"), get("y"), 1.0, 1.0));
        self.add(target, style, at, out);
    }

    fn image(&mut self, id: NodeId, style: &Rc<Style>, at: Matrix, out: &mut Vec<Node>) {
        let pictures = self.cascade.pictures;
        let (Some(element), Some(&index)) = (self.cascade.dom.element(id), pictures.shown.get(&id))
        else {
            return;
        };
        let picture: &Picture = &pictures.list[index];
        let natural = picture.size();
        let get = |name: &str| self.attribute(element, name, style);
        let (width, height) = match (get("width"), get("height")) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * natural.1 / natural.0),
            (None, Some(h)) => (h * natural.0 / natural.1, h),
            (None, None) => natural,
        };
        if width <= 0.0 || height <= 0.0 || !style.visible {
            return;
        }
        let at = at.after(&Matrix::place(
            get("x").unwrap_or(0.0),
            get("y").unwrap_or(0.0),
            1.0,
            1.0,
        ));
        let view = View {
            rect: Rect::new(0.0, 0.0, natural.0, natural.1),
            aspect: aspect_of(element),
        };
        let fit = view.fit((width, height));
        let [across, _, _, down, x, y] = fit.0;
        let (w, h) = (across * natural.0, down * natural.1);
        let (left, top) = (x.max(0.0), y.max(0.0));
        let (right, bottom) = ((x + w).min(width), (y + h).min(height));
        out.push(Node::Image {
            picture: picture.clone(),
            at: at.after(&Matrix::place(x, y, w, h)),
            shown: plain(
                rectangle(left, top, right - left, bottom - top, (0.0, 0.0)),
                at,
            ),
        });
    }

    fn steps(&self, element: &Element, style: &Style) -> Vec<Step> {
        let get = |name: &str| self.attribute(element, name, style);
        let or = |name: &str| get(name).unwrap_or(0.0);
        match element.tag.as_str() {
            "path" => parse(element.attribute("d").unwrap_or("")),
            "rect" => {
                let (w, h) = (or("width"), or("height"));
                if w <= 0.0 || h <= 0.0 {
                    return Vec::new();
                }
                let (rx, ry) = (get("rx"), get("ry"));
                let round = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                rectangle(or("x"), or("y"), w, h, round)
            }
            "circle" => match or("r") {
                r if r > 0.0 => ellipse(or("cx"), or("cy"), r, r),
                _ => Vec::new(),
            },
            "ellipse" => {
                let (rx, ry) = (get("rx"), get("ry"));
                let (rx, ry) = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                if rx <= 0.0 || ry <= 0.0 {
                    return Vec::new();
                }
                ellipse(or("cx"), or("cy"), rx, ry)
            }
            "line" => vec![
                Step::Move(Point::new(or("x1"), or("y1"))),
                Step::Line(Point::new(or("x2"), or("y2"))),
            ],
            _ => {
                let numbers = Scanner::new(element.attribute("points").unwrap_or("")).all();
                let points = numbers.as_chunks::<2>().0.iter();
                let mut steps: Vec<Step> =
                    points.map(|&[x, y]| Step::Line(Point::new(x, y))).collect();
                if let Some(Step::Line(first)) = steps.first().copied() {
                    steps[0] = Step::Move(first);
                    if element.tag == "polygon" {
                        steps.push(Step::Close);
                    }
                }
                steps
            }
        }
    }

    pub(super) fn shape(
        &mut self,
        steps: Vec<Step>,
        style: &Rc<Style>,
        at: Matrix,
        out: &mut Vec<Node>,
    ) {
        self.left = self.left.saturating_sub((steps.len() / 32) as u32);
        if steps.is_empty() || !style.visible {
            return;
        }
        if self.clipping {
            let mut shape = plain(steps, at);
            shape.even_odd = style.ink.clip_even_odd;
            out.push(Node::Shape(shape));
            return;
        }
        let ink = style.ink.clone();
        let fill = self.paint(&ink.fill, ink.fill_opacity, style, &steps, at);
        let width = ink.width.of(self.diagonal());
        let stroke = (width > 0.0)
            .then(|| self.paint(&ink.stroke, ink.stroke_opacity, style, &steps, at))
            .flatten();
        if fill.is_none() && stroke.is_none() {
            return;
        }
        let pen = || Pen {
            width,
            cap: ink.cap,
            join: ink.join,
            miter: ink.miter,
            dashes: ink
                .dashes
                .iter()
                .map(|d| d.of(self.diagonal()).max(0.0))
                .collect(),
            offset: ink.offset.of(self.diagonal()),
        };
        let stroke = stroke.map(|paint| (pen(), paint));
        out.push(Node::Shape(Shape {
            steps,
            at,
            even_odd: ink.even_odd,
            fill,
            stroke,
        }));
    }

    fn paint(
        &mut self,
        fill: &Fill,
        opacity: f32,
        style: &Rc<Style>,
        steps: &[Step],
        at: Matrix,
    ) -> Option<Paint> {
        let mut source = None;
        if let Fill::Url(name, _) = fill
            && let Some(id) = self.named(name, &["lineargradient", "radialgradient", "pattern"])
        {
            let around = bounds_of_steps(steps).unwrap_or_default();
            source = if self.cascade.dom.tag(id) == "pattern" {
                self.pattern(id, style, at, around)
            } else {
                self.gradient(id, style, at, around)
            };
        }
        let source = source.or_else(|| Some(PaintSource::Color(color_of(fill, style)?)))?;
        Some(Paint { source, opacity })
    }

    /// The element and those it takes missing attributes from.
    fn chain(&mut self, id: NodeId) -> Vec<NodeId> {
        let mut chain = vec![id];
        while chain.len() < 8 {
            let last = chain[chain.len() - 1];
            let name = self.element(last).and_then(address).map(str::to_owned);
            match name.and_then(|name| self.named(&name, &[])) {
                Some(next) if !chain.contains(&next) => chain.push(next),
                _ => break,
            }
        }
        chain
    }

    fn inherited(&self, chain: &[NodeId], name: &str) -> Option<&str> {
        let mut elements = chain.iter().filter_map(|&id| self.element(id));
        elements.find_map(|e| e.attribute(name))
    }

    fn gradient(
        &mut self,
        id: NodeId,
        style: &Rc<Style>,
        at: Matrix,
        around: Rect,
    ) -> Option<PaintSource> {
        let chain = self.chain(id);
        let mut stops: Vec<(f32, Color)> = Vec::new();
        for &source in &chain {
            for stop in self.child_ids(source) {
                if self.cascade.dom.tag(stop) != "stop" {
                    continue;
                }
                self.left = self.left.saturating_sub(1);
                let own = self.cascade.drawn(stop, style);
                let offset = self.element(stop)?.attribute("offset").unwrap_or("0");
                let offset = self.length(offset, &own, 1.0).unwrap_or(0.0);
                let least = stops.last().map_or(0.0, |s| s.0);
                let color = color_of(&own.effects.stop, &own).unwrap_or(Color::BLACK);
                let color = color.with_alpha(color.a * own.effects.stop_opacity);
                stops.push((offset.clamp(least, 1.0), color));
            }
            if !stops.is_empty() {
                break;
            }
        }
        match stops.as_slice() {
            [] => return None,
            [(_, only)] => return Some(PaintSource::Color(*only)),
            _ => {}
        }
        let of_shape = self.inherited(&chain, "gradientunits") != Some("userSpaceOnUse");
        if of_shape && (around.width <= 0.0 || around.height <= 0.0) {
            return stops.last().map(|s| PaintSource::Color(s.1));
        }
        let get = |name: &str, missing: &str| {
            let text = self.inherited(&chain, name).unwrap_or(missing);
            let whole = if of_shape { 1.0 } else { self.whole(name) };
            self.length(text, style, whole).unwrap_or(0.0)
        };
        let linear = self.cascade.dom.tag(id) == "lineargradient";
        let run = if linear {
            Run::Linear {
                from: Point::new(get("x1", "0%"), get("y1", "0%")),
                to: Point::new(get("x2", "100%"), get("y2", "0%")),
            }
        } else {
            let center = Point::new(get("cx", "50%"), get("cy", "50%"));
            let focus = |name: &str, missing: f32| match self.inherited(&chain, name) {
                Some(_) => get(name, "0"),
                None => missing,
            };
            Run::Radial {
                center,
                focus: Point::new(focus("fx", center.x), focus("fy", center.y)),
                inner: get("fr", "0"),
                radius: get("r", "50%"),
            }
        };
        let spread = match self.inherited(&chain, "spreadmethod") {
            Some("reflect") => Spread::Reflect,
            Some("repeat") => Spread::Repeat,
            _ => Spread::Pad,
        };
        let own = self
            .inherited(&chain, "gradienttransform")
            .map_or(Matrix::IDENTITY, transform);
        let at = if of_shape {
            at.after(&unit_square(around))
        } else {
            at
        };
        Some(PaintSource::Gradient(Arc::new(GradientPaint {
            run,
            spread,
            stops,
            at: at.after(&own),
        })))
    }

    fn pattern(
        &mut self,
        id: NodeId,
        style: &Rc<Style>,
        at: Matrix,
        around: Rect,
    ) -> Option<PaintSource> {
        if self.nested >= MOST_NESTED {
            return None;
        }
        let chain = self.chain(id);
        let of_shape = self.inherited(&chain, "patternunits") != Some("userSpaceOnUse");
        let get = |name: &str| {
            let text = self.inherited(&chain, name).unwrap_or("0");
            let whole = if of_shape { 1.0 } else { self.whole(name) };
            self.length(text, style, whole).unwrap_or(0.0)
        };
        let mut tile = Rect::new(get("x"), get("y"), get("width"), get("height"));
        if of_shape {
            tile = Rect::new(
                around.x + tile.x * around.width,
                around.y + tile.y * around.height,
                tile.width * around.width,
                tile.height * around.height,
            );
        }
        if tile.width <= 0.0 || tile.height <= 0.0 {
            return None;
        }
        let own = self
            .inherited(&chain, "patterntransform")
            .map_or(Matrix::IDENTITY, transform);
        let source = chain
            .iter()
            .copied()
            .find(|&id| !self.child_ids(id).is_empty())?;
        let view = chain.iter().find_map(|&id| view_of(self.element(id)?));
        let units = self.inherited(&chain, "patterncontentunits");
        let inside = match view {
            Some(view) => view.fit((tile.width, tile.height)),
            None if units == Some("objectBoundingBox") => {
                Matrix::place(0.0, 0.0, around.width, around.height)
            }
            None => Matrix::place(-tile.x, -tile.y, 1.0, 1.0),
        };
        let fresh = self.cascade.fresh(style);
        let own_style = self.cascade.drawn(source, &fresh);
        self.nested += 1;
        let mut nodes = Vec::new();
        self.children(source, &own_style, inside, &mut nodes);
        self.nested -= 1;
        Some(PaintSource::Pattern(Arc::new(Pattern {
            size: (tile.width, tile.height),
            nodes,
            at: at
                .after(&own)
                .after(&Matrix::place(tile.x, tile.y, 1.0, 1.0)),
        })))
    }

    fn clip(
        &mut self,
        id: NodeId,
        style: &Rc<Style>,
        at: Matrix,
        around: Rect,
    ) -> Option<Vec<Shape>> {
        if self.nested >= MOST_NESTED {
            return None;
        }
        let element = self.element(id)?;
        let of_shape = element.attribute("clippathunits") == Some("objectBoundingBox");
        let own = element
            .attribute("transform")
            .map_or(Matrix::IDENTITY, transform);
        let at = if of_shape {
            at.after(&unit_square(around))
        } else {
            at
        }
        .after(&own);
        let before = std::mem::replace(&mut self.clipping, true);
        self.nested += 1;
        let mut nodes = Vec::new();
        let own_style = self.cascade.fresh(style);
        self.children(id, &own_style, at, &mut nodes);
        self.nested -= 1;
        self.clipping = before;
        let mut shapes = Vec::new();
        collect(nodes, &mut shapes);
        Some(shapes)
    }

    fn mask(&mut self, id: NodeId, style: &Rc<Style>, at: Matrix, around: Rect) -> Option<Mask> {
        if self.nested >= MOST_NESTED || self.clipping {
            return None;
        }
        let element = self.element(id)?;
        let units = element.attribute("maskcontentunits");
        let alpha = ["mask-type", "style"].iter().any(|name| {
            let value = element.attribute(name).unwrap_or("");
            value.trim() == "alpha" || value.replace(' ', "").contains("mask-type:alpha")
        });
        let at = if units == Some("objectBoundingBox") {
            at.after(&unit_square(around))
        } else {
            at
        };
        let fresh = self.cascade.fresh(style);
        let own = self.cascade.drawn(id, &fresh);
        self.nested += 1;
        let mut nodes = Vec::new();
        self.children(id, &own, at, &mut nodes);
        self.nested -= 1;
        Some(Mask { nodes, alpha })
    }

    fn markers(&mut self, element: &Element, style: &Rc<Style>, at: Matrix, out: &mut Vec<Node>) {
        let ink = style.ink.clone();
        let none = ink.markers.iter().all(Option::is_none);
        if none || self.clipping || self.nested >= MOST_NESTED || !style.visible {
            return;
        }
        let corners = corners(&self.steps(element, style));
        let width = ink.width.of(self.diagonal());
        let last = corners.len().saturating_sub(1);
        for (i, (p, before, after)) in corners.into_iter().enumerate() {
            let mut kinds = Vec::new();
            if i == 0 {
                kinds.push(0);
            }
            if i > 0 && i < last {
                kinds.push(1);
            }
            if i == last {
                kinds.push(2);
            }
            for kind in kinds {
                let Some(name) = &ink.markers[kind] else {
                    continue;
                };
                let direction = match (before, after) {
                    (Some(a), Some(b)) if kind == 1 => Point::new(a.x + b.x, a.y + b.y),
                    (Some(a), _) if kind != 0 => a,
                    (_, Some(b)) => b,
                    _ => before.unwrap_or(Point::new(1.0, 0.0)),
                };
                self.left = self.left.saturating_sub(1);
                if self.left > 0
                    && let Some(id) = self.named(name, &["marker"])
                {
                    let place = (p, direction, kind == 0);
                    self.marker(id, style, width, at, place, out);
                }
            }
        }
    }

    fn marker(
        &mut self,
        id: NodeId,
        style: &Rc<Style>,
        width: f32,
        at: Matrix,
        (p, direction, start): (Point, Point, bool),
        out: &mut Vec<Node>,
    ) {
        let dom = self.cascade.dom;
        let Some(element) = dom.element(id) else {
            return;
        };
        let get = |name: &str, missing: f32| {
            let text = element.attribute(name);
            text.and_then(|t| self.length(t, style, 0.0))
                .unwrap_or(missing)
        };
        let size = (get("markerwidth", 3.0), get("markerheight", 3.0));
        let mut turn = direction.y.atan2(direction.x).to_degrees();
        match element.attribute("orient") {
            Some("auto") => {}
            Some("auto-start-reverse") if start => turn += 180.0,
            Some("auto-start-reverse") => {}
            other => turn = other.and_then(|o| o.trim().parse().ok()).unwrap_or(0.0),
        }
        let by = match element.attribute("markerunits") {
            Some("userSpaceOnUse") => 1.0,
            _ => width,
        };
        let view = view_of(element);
        let fit = view.map_or(Matrix::IDENTITY, |v| v.fit(size));
        let tip = fit.apply(Point::new(get("refx", 0.0), get("refy", 0.0)));
        let place = Matrix::place(p.x, p.y, 1.0, 1.0)
            .after(&transform(&format!("rotate({turn}) scale({by})")))
            .after(&Matrix::place(-tip.x, -tip.y, 1.0, 1.0));
        let at = at.after(&place);
        let fresh = self.cascade.fresh(style);
        let own = self.cascade.drawn(id, &fresh);
        self.nested += 1;
        let mut nodes = Vec::new();
        self.children(id, &own, at.after(&fit), &mut nodes);
        self.nested -= 1;
        if own.overflow.0 == crate::style::Overflow::Visible
            && element.attribute("overflow").is_some()
        {
            out.append(&mut nodes);
            return;
        }
        out.push(Node::Group(Group {
            opacity: 1.0,
            clips: vec![vec![plain(
                rectangle(0.0, 0.0, size.0, size.1, (0.0, 0.0)),
                at,
            )]],
            mask: None,
            nodes,
        }));
    }
}

/// From a square with sides of 1 to `rect`.
fn unit_square(rect: Rect) -> Matrix {
    Matrix::place(rect.x, rect.y, rect.width, rect.height)
}

fn plain(steps: Vec<Step>, at: Matrix) -> Shape {
    Shape {
        steps,
        at,
        even_odd: false,
        fill: Some(Paint {
            source: PaintSource::Color(Color::BLACK),
            opacity: 1.0,
        }),
        stroke: None,
    }
}

fn collect(nodes: Vec<Node>, out: &mut Vec<Shape>) {
    for node in nodes {
        match node {
            Node::Shape(shape) => out.push(shape),
            Node::Group(group) => collect(group.nodes, out),
            Node::Image { .. } => {}
        }
    }
}

fn bounds_of_steps(steps: &[Step]) -> Option<Rect> {
    let lines = flatten(steps, 1.0);
    bounds(lines.iter().flat_map(|l| &l.points).map(|p| p.0))
}

/// The box around `nodes` in the space of the element at `at`.
fn bounds_of(nodes: &[Node], at: &Matrix) -> Rect {
    fn points(nodes: &[Node], back: &Matrix, out: &mut Vec<Point>) {
        for node in nodes {
            match node {
                Node::Shape(shape) | Node::Image { shown: shape, .. } => {
                    let own = back.after(&shape.at);
                    for line in flatten(&shape.steps, 1.0) {
                        out.extend(line.points.iter().map(|p| own.apply(p.0)));
                    }
                }
                Node::Group(group) => points(&group.nodes, back, out),
            }
        }
    }
    let Some(back) = at.inverse() else {
        return Rect::default();
    };
    let mut found = Vec::new();
    points(nodes, &back, &mut found);
    bounds(found.into_iter()).unwrap_or_default()
}

/// The corners of a line, each with the direction it is reached and left in.
fn corners(steps: &[Step]) -> Vec<(Point, Option<Point>, Option<Point>)> {
    let mut out: Vec<(Point, Option<Point>, Option<Point>)> = Vec::new();
    let mut start = Point::default();
    let mut at = Point::default();
    let toward = |a: Point, b: Point| {
        let length = (b.x - a.x).hypot(b.y - a.y);
        (length > 0.0).then(|| Point::new((b.x - a.x) / length, (b.y - a.y) / length))
    };
    for step in steps {
        let (leave, reach, to) = match *step {
            Step::Move(to) => {
                (start, at) = (to, to);
                out.push((to, None, None));
                continue;
            }
            Step::Line(to) => (toward(at, to), toward(at, to), to),
            Step::Curve(a, b, to) => {
                let leave = toward(at, a).or(toward(at, b)).or(toward(at, to));
                let reach = toward(b, to).or(toward(a, to)).or(toward(at, to));
                (leave, reach, to)
            }
            Step::Close => (toward(at, start), toward(at, start), start),
        };
        if let Some(last) = out.last_mut() {
            last.2 = leave;
        }
        out.push((to, reach, None));
        at = to;
    }
    out
}

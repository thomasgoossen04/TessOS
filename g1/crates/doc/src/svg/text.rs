//! Text in a drawing, as the outlines of its letters.

use std::rc::Rc;

use g1_ui::Point;

use crate::html::{Element, Kind, NodeId};
use crate::style::{Anchor, Baseline, Display, Style};

use super::Node;
use super::build::Builder;
use super::path::{Matrix, Step, quadratic};

const MOST_LETTERS: usize = 100_000;

struct Letter {
    c: char,
    style: Rc<Style>,
    /// Where it is put, if it doesn't follow the one before.
    x: Option<f32>,
    y: Option<f32>,
    dx: f32,
    dy: f32,
}

/// The places an element gives its letters, and how many of them it has had.
#[derive(Default)]
struct Places {
    x: Vec<f32>,
    y: Vec<f32>,
    dx: Vec<f32>,
    dy: Vec<f32>,
    used: usize,
}

#[derive(Default)]
struct Letters {
    list: Vec<Letter>,
    places: Vec<Places>,
    /// Whether a space here follows another and vanishes.
    after_space: bool,
}

impl Builder<'_, '_> {
    pub(super) fn text(&mut self, id: NodeId, style: &Rc<Style>, at: Matrix, out: &mut Vec<Node>) {
        let mut letters = Letters {
            after_space: true,
            ..Letters::default()
        };
        self.letters(id, style, false, &mut letters);
        while letters.list.last().is_some_and(|l| l.c == ' ') {
            letters.list.pop();
        }
        self.left = self.left.saturating_sub((letters.list.len() / 8) as u32);
        let places = self.place(&letters.list);
        let mut from = 0;
        while from < letters.list.len() {
            let style = letters.list[from].style.clone();
            let same = |l: &Letter| Rc::ptr_eq(&l.style, &style);
            let count = letters.list[from..].iter().take_while(|l| same(l)).count();
            let mut steps = Vec::new();
            for i in from..from + count {
                self.outline(&letters.list[i], places[i], &mut steps);
            }
            self.shape(steps, &style, at, out);
            from += count;
        }
    }

    fn places(&self, element: &Element, style: &Style) -> Places {
        let list = |name: &str| -> Vec<f32> {
            let whole = if name.ends_with('x') {
                self.viewport.0
            } else {
                self.viewport.1
            };
            let text = element.attribute(name).unwrap_or("");
            text.split(|c: char| c == ',' || c.is_ascii_whitespace())
                .filter(|v| !v.is_empty())
                .map_while(|v| self.length(v, style, whole))
                .collect()
        };
        Places {
            x: list("x"),
            y: list("y"),
            dx: list("dx"),
            dy: list("dy"),
            used: 0,
        }
    }

    fn letters(&mut self, id: NodeId, style: &Rc<Style>, keep: bool, out: &mut Letters) {
        let dom = self.cascade.dom;
        let Some(element) = dom.element(id) else {
            return;
        };
        let keep = match element.attribute("xml:space") {
            Some(space) => space == "preserve",
            None => keep,
        };
        out.places.push(self.places(element, style));
        for child in dom.children(id) {
            match &dom.node(child).kind {
                Kind::Text(text) => {
                    let keep = keep || !style.white_space.collapse;
                    text.chars().for_each(|c| out.push(c, style, keep));
                }
                Kind::Element(element) if matches!(element.tag.as_str(), "tspan" | "a") => {
                    let own = self.cascade.drawn(child, style);
                    if own.display != Display::None {
                        self.letters(child, &own, keep, out);
                    }
                }
                Kind::Element(_) => {}
            }
        }
        out.places.pop();
    }

    /// Where each letter's pen starts. Text from one given place to the next is moved as a whole
    /// by its anchor.
    fn place(&mut self, letters: &[Letter]) -> Vec<Point> {
        let mut out: Vec<Point> = Vec::with_capacity(letters.len());
        let mut pen = Point::default();
        let mut chunk = 0;
        let settle = |out: &mut Vec<Point>, chunk: usize, end: f32| {
            let Some(first) = out.get(chunk).copied() else {
                return;
            };
            let by = match letters[chunk].style.ink.anchor {
                Anchor::Start => return,
                Anchor::Middle => 0.5,
                Anchor::End => 1.0,
            };
            out[chunk..]
                .iter_mut()
                .for_each(|p| p.x -= (end - first.x) * by);
        };
        for letter in letters {
            if letter.x.is_some() || letter.y.is_some() {
                settle(&mut out, chunk, pen.x);
                chunk = out.len();
            }
            pen.x = letter.x.unwrap_or(pen.x) + letter.dx;
            pen.y = letter.y.unwrap_or(pen.y) + letter.dy;
            out.push(pen);
            let style = &letter.style;
            let fonts = &mut *self.cascade.fonts;
            let face = fonts.face(&style.families, style.weight, style.italic);
            pen.x += fonts.advance(face, letter.c) * style.font_size + style.letter_spacing;
        }
        settle(&mut out, chunk, pen.x);
        out
    }

    fn outline(&mut self, letter: &Letter, at: Point, out: &mut Vec<Step>) {
        let style = &letter.style;
        let fonts = &mut *self.cascade.fonts;
        let face = fonts.face(&style.families, style.weight, style.italic);
        let glyph = fonts.glyph(face, letter.c);
        let Some(id) = glyph.id else { return };
        let (ascent, descent) = fonts.exact_metrics(face);
        let size = style.font_size;
        let down = match style.ink.baseline {
            Baseline::Alphabetic => 0.0,
            Baseline::Middle => 0.26,
            Baseline::Central => (ascent - descent) / 2.0,
            Baseline::Hanging => ascent * 0.8,
            Baseline::Top => ascent,
            Baseline::Bottom => -descent,
        };
        let curves = glyph.font.outline(id);
        let copies: &[f32] = if face.thicken { &[0.0, 0.03] } else { &[0.0] };
        for by in copies {
            let place = |p: Point| Point::new(at.x + (p.x + by) * size, at.y + (p.y + down) * size);
            let mut last = None;
            for &[from, control, to] in &curves {
                if last != Some(from) {
                    out.push(Step::Move(place(from)));
                }
                out.push(quadratic(place(from), place(control), place(to)));
                last = Some(to);
            }
        }
    }
}

impl Letters {
    fn push(&mut self, c: char, style: &Rc<Style>, keep: bool) {
        let space = c.is_ascii_whitespace();
        if space && !keep && (self.after_space || c == '\n' && self.list.is_empty()) {
            return;
        }
        if self.list.len() >= MOST_LETTERS {
            return;
        }
        self.after_space = space;
        let find = |list: fn(&Places) -> &Vec<f32>| {
            let mut places = self.places.iter().rev();
            places.find_map(|p| list(p).get(p.used).copied())
        };
        self.list.push(Letter {
            c: if space { ' ' } else { c },
            style: style.clone(),
            x: find(|p| &p.x),
            y: find(|p| &p.y),
            dx: find(|p| &p.dx).unwrap_or(0.0),
            dy: find(|p| &p.dy).unwrap_or(0.0),
        });
        self.places.iter_mut().for_each(|p| p.used += 1);
    }
}

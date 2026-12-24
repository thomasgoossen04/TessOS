//! SVG: a drawing is read from its elements once their styles are known, and turned into pixels at
//! the size it is shown at. `build` and `text` make the drawing, `draw` paints it with `raster`,
//! and `path` has the geometry both use.

mod build;
mod draw;
pub(crate) mod path;
pub(crate) mod raster;
mod text;

use std::borrow::Cow;
use std::sync::Arc;

use g1_ui::{Color, Point, Rect};

use crate::css::{Media, Sheet};
use crate::document::data_url;
use crate::fonts::Fonts;
use crate::html::{Dom, Kind, NodeId, parse};
use crate::image::{Picture, Pictures};
use crate::style::{Sheets, compute};

pub(crate) use build::build;
pub(crate) use path::{Cap, Join};

use path::{Matrix, Pen, Step};
use raster::{Run, Spread};

/// An `<svg>` element, ready to be painted at any size.
#[derive(Debug)]
pub(crate) struct Drawing {
    /// In CSS pixels.
    pub(crate) size: (f32, f32),
    /// Whether it has only a shape, and gets as wide as there is space.
    pub(crate) fills: bool,
    view: Option<View>,
    nodes: Vec<Node>,
}

/// The part of its own space a drawing shows, and how that fits where it is shown.
#[derive(Clone, Copy, Debug)]
struct View {
    rect: Rect,
    aspect: Aspect,
}

/// `preserveAspectRatio`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aspect {
    /// Where it goes in the room that is left: 0 the start, 1 the end; `None` stretches it.
    align: Option<(f32, f32)>,
    /// Whether it covers all of its place and is cut off, rather than all of it being shown.
    slice: bool,
}

impl Default for Aspect {
    fn default() -> Aspect {
        Aspect {
            align: Some((0.5, 0.5)),
            slice: false,
        }
    }
}

#[derive(Debug)]
enum Node {
    Shape(Shape),
    Image {
        picture: Picture,
        /// From the unit square to the drawing.
        at: Matrix,
        /// The part of it that is shown.
        shown: Shape,
    },
    Group(Group),
}

#[derive(Clone, Debug)]
struct Shape {
    steps: Vec<Step>,
    /// From the shape's own space to the drawing's.
    at: Matrix,
    even_odd: bool,
    fill: Option<Paint>,
    stroke: Option<(Pen, Paint)>,
}

/// Things that are faded or cut off as one.
#[derive(Debug, Default)]
struct Group {
    opacity: f32,
    /// Each a set of shapes that lets through what is under any of them.
    clips: Vec<Vec<Shape>>,
    mask: Option<Mask>,
    nodes: Vec<Node>,
}

#[derive(Debug)]
struct Mask {
    nodes: Vec<Node>,
    /// Whether only its alpha counts, and not how bright it is.
    alpha: bool,
}

#[derive(Clone, Debug)]
struct Paint {
    source: PaintSource,
    opacity: f32,
}

#[derive(Clone, Debug)]
enum PaintSource {
    Color(Color),
    Gradient(Arc<GradientPaint>),
    Pattern(Arc<Pattern>),
}

#[derive(Debug)]
struct GradientPaint {
    run: Run,
    spread: Spread,
    stops: Vec<(f32, Color)>,
    /// From the gradient's space to the drawing's.
    at: Matrix,
}

#[derive(Debug)]
struct Pattern {
    size: (f32, f32),
    nodes: Vec<Node>,
    /// From the first tile, whose corner is at 0, 0, to the drawing's space.
    at: Matrix,
}

impl View {
    /// From the drawing's own space to a place of this size.
    fn fit(&self, size: (f32, f32)) -> Matrix {
        let (x, y) = (size.0 / self.rect.width, size.1 / self.rect.height);
        let Some(align) = self.aspect.align else {
            return Matrix::place(-self.rect.x * x, -self.rect.y * y, x, y);
        };
        let by = if self.aspect.slice {
            x.max(y)
        } else {
            x.min(y)
        };
        let place = |whole: f32, part: f32, start: f32, align: f32| {
            (whole - part * by) * align - start * by
        };
        Matrix::place(
            place(size.0, self.rect.width, self.rect.x, align.0),
            place(size.1, self.rect.height, self.rect.y, align.1),
            by,
            by,
        )
    }
}

/// Whether a file is likely an SVG: markup with an `<svg>` near its start.
pub(crate) fn is_svg(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(4096)];
    let text = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
    text.trim_ascii_start().starts_with(b"<") && start.windows(4).any(|w| w == b"<svg")
}

/// Reads an SVG file. Only images inside the file itself are shown in it.
pub(crate) fn read(source: &str) -> Option<Drawing> {
    let mut dom = parse(&with_entities(source));
    for node in &mut dom.nodes {
        if let Kind::Element(element) = &mut node.kind
            && let Some(name) = element.tag.strip_prefix("svg:")
        {
            element.tag = name.to_owned();
        }
    }
    let ids = 0..dom.nodes.len() as NodeId;
    let mut sheet = Sheet::default();
    for id in ids.clone().filter(|&id| dom.tag(id) == "style") {
        sheet.add(&dom.text(id), "", &mut |_| None);
    }
    let root = ids.clone().find(|&id| dom.tag(id) == "svg")?;
    let mut pictures = Pictures::default();
    for id in ids {
        if let Some(bytes) = image_address(&dom, id).and_then(|url| data_url(&url))
            && let Ok(image) = crate::image::decode_pixels(&bytes)
        {
            pictures.shown.insert(id, pictures.list.len());
            pictures.list.push(Picture::Pixels(image));
        }
    }
    let sheets = Sheets::page(sheet, false, String::new());
    let media = Media {
        width: 300.0,
        height: 150.0,
        dark: false,
    };
    let (tree, _) = compute(&dom, &sheets, &mut Fonts::default(), &media, &pictures);
    let index = *tree.drawn.get(&root)?;
    let mut drawing = Arc::into_inner(tree.drawings.into_iter().nth(index)?)?;
    drawing.view = drawing.view.or(Some(View {
        rect: Rect::new(0.0, 0.0, drawing.size.0, drawing.size.1),
        aspect: Aspect {
            align: None,
            slice: false,
        },
    }));
    Some(drawing)
}

/// The address of the picture an SVG `<image>` shows.
pub(crate) fn image_address(dom: &Dom, id: NodeId) -> Option<String> {
    let element = dom.element(id).filter(|e| e.tag == "image")?;
    let address = element
        .attribute("href")
        .or(element.attribute("xlink:href"))?;
    Some(address.trim().to_owned())
}

/// `source` with the entities its doctype declares filled in, as some drawing programs write their
/// styles.
fn with_entities(source: &str) -> Cow<'_, str> {
    const LONGEST: usize = 1 << 25;
    let declared = source.find("<!DOCTYPE").and_then(|start| {
        let open = start + source[start..].find(['[', '>'])?;
        let list = source[open..].strip_prefix('[')?;
        let end = list.find("]>").or(list.find(']'))?;
        Some((start, &list[..end], &list[end..]))
    });
    let Some((start, list, rest)) = declared else {
        return Cow::Borrowed(source);
    };
    let mut entities: Vec<(&str, &str)> = Vec::new();
    for part in list.split("<!ENTITY").skip(1) {
        let Some((name, rest)) = part.trim_start().split_once(|c: char| c.is_whitespace()) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            continue;
        };
        if let Some((value, _)) = rest[1..].split_once(quote) {
            entities.push((name, value));
        }
    }
    let mut out = source[..start].to_owned();
    let mut pieces = rest.split_once('>').map_or("", |r| r.1).split('&');
    out.push_str(pieces.next().unwrap_or(""));
    for piece in pieces {
        let named = piece.split_once(';');
        let found = named.and_then(|(name, rest)| {
            let entity = entities.iter().find(|e| e.0 == name)?;
            Some((entity.1, rest))
        });
        match found {
            Some((value, rest)) if out.len() + value.len() <= LONGEST => {
                out.push_str(value);
                out.push_str(rest);
            }
            _ => {
                out.push('&');
                out.push_str(piece);
            }
        }
    }
    Cow::Owned(out)
}

fn bounds(points: impl Iterator<Item = Point>) -> Option<Rect> {
    let mut found: Option<(Point, Point)> = None;
    for p in points {
        let (low, high) = found.unwrap_or((p, p));
        found = Some((
            Point::new(low.x.min(p.x), low.y.min(p.y)),
            Point::new(high.x.max(p.x), high.y.max(p.y)),
        ));
    }
    let (low, high) = found?;
    Some(Rect::new(low.x, low.y, high.x - low.x, high.y - low.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const NONE: [u8; 4] = [0; 4];

    /// Draws what is in a 20 by 20 `<svg>` and gives the pixels at some places.
    fn pixels<const N: usize>(content: &str, at: [(u32, u32); N]) -> [[u8; 4]; N] {
        let source = format!("<svg width=20 height=20>{content}</svg>");
        let image = read(&source)
            .expect("an svg")
            .render((20.0, 20.0), (20, 20));
        at.map(|(x, y)| {
            let i = ((y * 20 + x) * 4) as usize;
            std::array::from_fn(|c| image.pixels()[i + c])
        })
    }

    #[test]
    fn draws_basic_shapes() {
        for shape in [
            "<rect x=5 y=5 width=10 height=10 fill=red />",
            "<circle cx=10 cy=10 r=5 fill=red />",
            "<ellipse cx=10 cy=10 rx=5 ry=6 style='fill:red'/>",
            "<polygon points='5,5 15,5 15,15 5,15' fill=red />",
            "<path d='M5 5h10v10h-10z' fill=red />",
            "<line x1=0 y1=10 x2=20 y2=10 stroke=red stroke-width=8 />",
            "<g transform='translate(5 5) scale(10)' fill=red><rect width=1 height=1 /></g>",
            "<rect x=25% y=25% width=50% height=50% fill=red />",
            "<svg:g><svg:rect x=5 y=5 width=10 height=10 fill=red /></svg:g>",
        ] {
            assert_eq!(pixels(shape, [(10, 10), (10, 2)]), [RED, NONE], "{shape}");
        }
    }

    #[test]
    fn declared_entities_are_filled_in() {
        let source = "<?xml version='1.0'?><!DOCTYPE svg [ <!ENTITY a \"fill:red;\"> <!ENTITY b 'x>'> ]>\
                      <svg width='9' height='9'><rect width='9' height='9' style='&a;'/>&amp;&c;</svg>";
        let image = read(source).expect("an svg").render((9.0, 9.0), (9, 9));
        assert_eq!(image.pixels()[..4], RED);
        for damaged in [
            "<!DOCTYPE",
            "<!DOCTYPE a [",
            "<!DOCTYPE a [<!ENTITY",
            "<!DOCTYPE a []",
        ] {
            with_entities(damaged);
        }
    }

    #[test]
    fn strokes_have_joins_and_caps() {
        let line = |more: &str| {
            format!("<path d='M4 14V4H14' fill=none stroke=red stroke-width=4 {more} />")
        };
        let at = [(2, 2), (4, 15), (8, 8), (4, 10)];
        assert_eq!(pixels(&line(""), at), [RED, NONE, NONE, RED]);
        let [corner, end, ..] = pixels(&line("stroke-linejoin=bevel stroke-linecap=square"), at);
        assert_eq!((corner[3] < 60, end), (true, RED));
        let round = pixels(&line("stroke-linejoin=round"), at);
        assert!(round[0][3] < 200 && round[3] == RED);
    }

    #[test]
    fn fill_rules_decide_about_holes() {
        let ring = |rule: &str| {
            format!("<path fill=red fill-rule={rule} d='M0 0H20V20H0zM5 5H15V15H5z' />")
        };
        assert_eq!(pixels(&ring("nonzero"), [(10, 10)]), [RED]);
        assert_eq!(pixels(&ring("evenodd"), [(10, 10), (2, 2)]), [NONE, RED]);
    }

    #[test]
    fn used_parts_take_the_style_of_where_they_are_used() {
        let content = "<style>.b { fill: blue }</style>\
            <symbol id=s viewBox='0 0 1 1'><rect width=1 height=1 /></symbol>\
            <g fill=red><use href='#s' width=10 height=10 /></g>\
            <use xlink:href='#s' x=10 y=10 width=10 height=10 class=b />\
            <g color=red><rect y=10 width=5 height=5 fill=currentColor /></g>";
        let found = pixels(content, [(5, 5), (15, 15), (15, 5), (2, 12)]);
        assert_eq!(found, [RED, BLUE, NONE, RED]);
    }

    #[test]
    fn gradients_follow_the_shape_or_the_drawing() {
        let content = "<linearGradient id=a><stop stop-color=red /><stop offset=1 stop-color=blue /></linearGradient>\
            <linearGradient id=b href='#a' gradientUnits=userSpaceOnUse x1=100 x2=200 />\
            <radialGradient id=c href='#a' />\
            <rect width=20 height=5 fill='url(#a)'/><rect y=5 width=20 height=5 fill='url(#b)'/>\
            <rect y=10 width=20 height=10 fill='url(#c)'/><rect width=1 height=1 fill='url(#d) blue'/>";
        let [left, right, user, center, corner, missing] = pixels(
            content,
            [(1, 2), (19, 2), (19, 7), (10, 15), (0, 19), (0, 0)],
        );
        assert!(left[0] > 230 && right[2] > 230, "{left:?} {right:?}");
        assert_eq!(user, RED);
        assert!(center[0] > 200, "{center:?}");
        assert_eq!((corner, missing), (BLUE, BLUE));
    }

    #[test]
    fn groups_are_clipped_masked_and_faded() {
        let content = "<clipPath id=c><rect width=10 height=20 /></clipPath>\
            <mask id=m><rect width=20 height=10 fill=white /></mask>\
            <g clip-path='url(#c)' mask='url(#m)'><rect width=20 height=20 fill=red /></g>\
            <g opacity=0.5><rect x=10 y=10 width=10 height=10 fill=red /><rect x=10 y=10 width=10 height=10 fill=blue /></g>";
        let found = pixels(content, [(5, 5), (15, 5), (5, 15), (15, 15)]);
        assert_eq!(found, [RED, NONE, NONE, [0, 0, 255, 128]]);
    }

    #[test]
    fn patterns_repeat_and_markers_follow_lines() {
        let content = "<pattern id=p width=4 height=4 patternUnits=userSpaceOnUse>\
            <rect width=2 height=4 fill=red /></pattern><rect width=20 height=8 fill='url(#p)'/>\
            <marker id=m orient=auto markerWidth=4 markerHeight=4 refY=2><rect width=4 height=4 fill=blue /></marker>\
            <path d='M5 10V15' stroke=red marker-end='url(#m)'/>";
        let found = pixels(
            content,
            [(0, 4), (3, 4), (16, 4), (18, 4), (5, 17), (5, 19)],
        );
        assert_eq!(found, [RED, NONE, RED, NONE, BLUE, NONE]);
    }

    #[test]
    fn text_is_drawn_from_its_anchor() {
        let text = |anchor: &str| {
            let content = format!(
                "<text x=10 y=18 font-size=20 font-family=Inter text-anchor={anchor} fill=red>H<tspan>I</tspan></text>"
            );
            let source = format!("<svg width=20 height=20>{content}</svg>");
            let image = read(&source)
                .expect("an svg")
                .render((20.0, 20.0), (20, 20));
            let ink = |x: usize| (0..20).any(|y| image.pixels()[(y * 20 + x) * 4 + 3] > 100);
            (0..20)
                .filter(|&x| ink(x))
                .fold((20, 0), |(a, b), x| (a.min(x), b.max(x)))
        };
        assert!(text("start").0 >= 10);
        assert!(text("end").1 <= 10);
        let (left, right) = text("middle");
        assert!(left < 5 && right > 14, "{left} {right}");
    }

    #[test]
    fn the_view_box_scales_and_keeps_its_shape() {
        let drawing = |more: &str| {
            let source =
                format!("<svg viewBox='0 0 10 5' {more}><rect width=10 height=5 fill=red /></svg>");
            read(&source).expect("an svg")
        };
        let wide = drawing("");
        assert_eq!((wide.size, wide.fills), ((10.0, 5.0), true));
        let half = drawing("width=40");
        assert_eq!((half.size, half.fills), ((40.0, 20.0), false));
        let column = |drawing: Drawing| {
            let image = drawing.render((20.0, 20.0), (20, 20));
            [2, 10, 18].map(|y| image.pixels()[(y * 20 + 10) * 4 + 3])
        };
        assert_eq!(column(wide), [0, 255, 0]);
        assert_eq!(column(drawing("preserveAspectRatio=none")), [255; 3]);
        assert_eq!(
            column(drawing("preserveAspectRatio='xMidYMin'")),
            [255, 0, 0]
        );
    }

    #[test]
    fn shows_images_in_the_file() {
        let red =
            "data:image/gif;base64,R0lGODlhAQABAPAAAP8AAAAAACH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==";
        let content = format!(
            "<image x=5 y=5 width=10 height=10 href='{red}'/><image width=5 height=5 href='a.png'/>"
        );
        assert_eq!(pixels(&content, [(10, 10), (2, 2)]), [RED, NONE]);
    }

    #[test]
    fn drawings_made_to_take_forever_end() {
        let start = std::time::Instant::now();
        let used = |i: usize| format!("<use href='#a{i}'/>").repeat(10);
        let levels: String = (0..12)
            .map(|i| format!("<g id=a{}>{}</g>", i + 1, used(i)))
            .collect();
        let zigzag = "L0 0L20 9999".repeat(20_000);
        for content in [
            format!("<path id=a0 d='M0 0h9' stroke=red />{levels}"),
            format!("<path id=a0 d='M0 0{}'/>{levels}", "h1".repeat(50_000)),
            format!(
                "<path id=a0 d='M0 0{zigzag}' stroke=red stroke-dasharray=1 /><use href='#a0'/>"
            ),
        ] {
            pixels(&content, [(0, 0)]);
        }
        assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
    }

    #[test]
    fn drawings_that_refer_to_themselves_end() {
        for content in [
            "<g id=a><use href='#a'/><use href='#a'/></g>",
            "<pattern id=p width=9 height=9><rect width=9 height=9 fill='url(#p)'/></pattern><rect width=9 height=9 fill='url(#p)'/>",
            "<clipPath id=c><rect width=9 height=9 clip-path='url(#c)'/></clipPath><rect width=9 height=9 clip-path='url(#c)'/>",
            "<mask id=m><g mask='url(#m)'><rect width=9 height=9 /></g></mask><rect width=9 height=9 mask='url(#m)'/>",
            "<marker id=m><path d='M0 0h9' marker-start='url(#m)' marker-end='url(#m)'/></marker><path d='M0 0h9' marker-start='url(#m)'/>",
            "<linearGradient id=a href='#b'/><linearGradient id=b href='#a'/><rect width=9 height=9 fill='url(#a)'/>",
        ] {
            pixels(content, [(0, 0)]);
        }
    }
}

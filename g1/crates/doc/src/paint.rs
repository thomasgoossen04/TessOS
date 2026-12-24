//! Turns the visible part of a layout into draw commands, and remembers where on the screen the
//! text, links and scrolling parts ended up for the input of the next frame.

use g1_core::HashMap;
use g1_ui::{Color, DrawCommand, Image, Point, Rect};

use crate::fonts::Fonts;
use crate::image::{Picture, shrink};
use crate::layout::{BoxLook, Group, GroupKind, Item, Layout, Look, TextLook};
use crate::style::{
    BOTTOM, BackgroundImage, BackgroundSize, Edge, Gradient, GradientShape, LEFT, RIGHT, START,
    Size, Stroke, TOP, of_layer,
};
use crate::svg::path::Matrix;
use crate::svg::raster::{Canvas, Run, Shade, Spread, table};

/// Items are skipped this many at a time when none of them can be seen.
const CHUNK: usize = 128;
const MOST_BANDS: f32 = 128.0;
/// Larger pictures don't fit the textures of every GPU.
const LARGEST_PICTURE: f32 = 8192.0;
/// Drawings and gradients are made with at most this many pixels, and gradients this wide.
const MOST_DRAWN: f32 = 16_777_216.0;
const LARGEST_GRADIENT: f32 = 1024.0;
/// Small tiles are joined into images of about this size, so that a page of them is few commands.
const TILES: f32 = 512.0;
const MOST_KEPT: usize = 24 << 20;

/// What an image was made of, and its size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    /// A picture by its index, or a gradient by its address in memory.
    source: Source,
    size: (u32, u32),
    /// How many tiles it has across and down.
    tiles: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Source {
    Picture(usize),
    Gradient(usize),
}

/// Images made for the size they are shown at.
#[derive(Default)]
pub(crate) struct Cache {
    /// With the frame each was last used in.
    images: HashMap<Key, (Image, u64)>,
    frame: u64,
}

impl Cache {
    /// Gradients are known by their address, which is theirs only as long as the layout is.
    pub(crate) fn forget_gradients(&mut self) {
        let is_picture = |key: &Key| matches!(key.source, Source::Picture(_));
        self.images.retain(|key, _| is_picture(key));
    }

    fn get(&mut self, key: Key, make: impl FnOnce() -> Image) -> Image {
        if let Some((image, used)) = self.images.get_mut(&key) {
            *used = self.frame;
            return image.clone();
        }
        let image = make();
        self.images.insert(key, (image.clone(), self.frame));
        image
    }

    /// Ends a frame, and drops what it didn't use when there is a lot.
    fn end_frame(&mut self) {
        let pixels = |i: &Image| i.width() as usize * i.height() as usize;
        let kept: usize = self.images.values().map(|(i, _)| pixels(i)).sum();
        if kept > MOST_KEPT {
            let frame = self.frame;
            self.images.retain(|_, (_, used)| *used == frame);
        }
        self.frame += 1;
    }
}

/// `image` next to itself, `across` by `down` times, in an image of `size`.
fn tiled(image: &Image, (across, down): (u32, u32), size: (u32, u32)) -> Image {
    let canvas = Canvas::from_image(image);
    let shade = Shade::Tile {
        back: Matrix::place(
            0.0,
            0.0,
            across as f32 / size.0 as f32,
            down as f32 / size.1 as f32,
        ),
        canvas: &canvas,
        size: (1.0, 1.0),
        repeat: true,
    };
    shade.image(size.0 as usize, size.1 as usize)
}

/// The vertical extent of each `CHUNK` of items.
pub(crate) fn chunks(layout: &Layout) -> Vec<(f32, f32)> {
    let extent = |item: &Item| {
        let mut rect = spread(item);
        let mut index = item.group;
        while index != 0 {
            let group = &layout.groups[index as usize - 1];
            if matches!(group.kind, GroupKind::Fixed) {
                return (f32::MIN, f32::MAX);
            }
            rect = group.rect;
            index = group.parent;
        }
        (rect.y, rect.bottom())
    };
    let join = |a: (f32, f32), b: (f32, f32)| (a.0.min(b.0), a.1.max(b.1));
    let chunks = layout.items.chunks(CHUNK);
    chunks
        .map(|items| items.iter().map(extent).fold((f32::MAX, f32::MIN), join))
        .collect()
}

/// An item's box with its shadows.
fn spread(item: &Item) -> Rect {
    let mut rect = item.rect;
    if let Look::Box(look) = &item.look {
        for s in look.shadows.iter().filter(|s| !s.inset) {
            let reach = s.blur * 1.5 + s.spread.max(0.0) + s.x.abs().max(s.y.abs());
            let r = item.rect.outset(reach);
            let (x, y) = (rect.x.min(r.x), rect.y.min(r.y));
            let (right, bottom) = (rect.right().max(r.right()), rect.bottom().max(r.bottom()));
            rect = Rect::new(x, y, right - x, bottom - y);
        }
    }
    rect
}

/// Where a group is drawn: how far its content is moved, and what of it can be seen.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Shown {
    pub(crate) move_x: f32,
    pub(crate) move_y: f32,
    pub(crate) clip: Rect,
}

/// Text on the screen: its item and box.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShownText {
    pub(crate) item: usize,
    pub(crate) rect: Rect,
    pub(crate) clip: Rect,
}

#[derive(Default)]
pub(crate) struct Screen {
    /// Entry 0 is the page, the others are the groups.
    pub(crate) groups: Vec<Shown>,
    pub(crate) texts: Vec<ShownText>,
    pub(crate) links: Vec<(Rect, u32)>,
}

pub(crate) struct Painter<'a> {
    pub(crate) layout: &'a Layout,
    pub(crate) chunks: &'a [(f32, f32)],
    pub(crate) fonts: &'a mut Fonts,
    pub(crate) pictures: &'a [Picture],
    /// Pictures by the address style sheets give them.
    pub(crate) addresses: &'a HashMap<String, usize>,
    pub(crate) cache: &'a mut Cache,
    pub(crate) zoom: f32,
    /// Target pixels per logical pixel.
    pub(crate) scale: f32,
    pub(crate) size: (f32, f32),
    pub(crate) selection: (usize, usize),
    pub(crate) selection_color: Color,
    pub(crate) out: Vec<DrawCommand>,
    pub(crate) screen: Screen,
}

impl Painter<'_> {
    /// Paints everything visible; `offsets` are how far the page and the groups are scrolled.
    pub(crate) fn paint(&mut self, page: (f32, f32), offsets: &HashMap<u32, (f32, f32)>) {
        let view = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        self.screen.groups.push(Shown {
            move_x: -page.0,
            move_y: -page.1,
            clip: view,
        });
        for (i, group) in self.layout.groups.iter().enumerate() {
            let shown = self.shown(group, offsets.get(&(i as u32 + 1)), view);
            self.screen.groups.push(shown);
        }
        let (top, bottom) = (page.1, page.1 + self.size.1 / self.zoom);
        let layout = self.layout;
        let mut round = 0;
        for (c, items) in layout.items.chunks(CHUNK).enumerate() {
            let (from, to) = self.chunks[c];
            if to < top || from > bottom {
                continue;
            }
            for (i, item) in items.iter().enumerate() {
                let shown = self.screen.groups[item.group as usize];
                let extent = self.place(spread(item), &shown);
                if extent.intersect(shown.clip).is_empty() && !thin(extent, shown.clip) {
                    continue;
                }
                let clip = self.round_clip(item.group);
                if clip != round {
                    self.set_round(round, clip);
                    round = clip;
                }
                self.item(c * CHUNK + i, item, &shown);
            }
        }
        self.set_round(round, 0);
        self.cache.end_frame();
    }

    fn shown(&self, group: &Group, offset: Option<&(f32, f32)>, view: Rect) -> Shown {
        let parent = self.screen.groups[group.parent as usize];
        if matches!(group.kind, GroupKind::Fixed) {
            return Shown {
                move_x: 0.0,
                move_y: 0.0,
                clip: view,
            };
        }
        let (x, y) = match (&group.kind, offset) {
            (GroupKind::Scroll(..), Some(&offset)) => offset,
            _ => (0.0, 0.0),
        };
        Shown {
            move_x: parent.move_x - x,
            move_y: parent.move_y - y,
            clip: self.place(group.rect, &parent).intersect(parent.clip),
        }
    }

    /// The innermost group around `group`, itself included, that cuts off corners.
    fn round_clip(&self, mut group: u32) -> u32 {
        while group != 0 && self.layout.groups[group as usize - 1].radius <= 0.0 {
            group = self.layout.groups[group as usize - 1].parent;
        }
        group
    }

    fn set_round(&mut self, from: u32, to: u32) {
        if from != 0 {
            self.out.push(DrawCommand::PopClip);
        }
        if to != 0 {
            let group = &self.layout.groups[to as usize - 1];
            let parent = self.screen.groups[group.parent as usize];
            self.out.push(DrawCommand::PushClip {
                rect: self.place(group.rect, &parent),
                corner_radius: group.radius * self.zoom,
            });
        }
    }

    /// A rectangle of the page on the screen, its edges on whole pixels.
    fn place(&self, rect: Rect, shown: &Shown) -> Rect {
        let scale = self.scale;
        let snap = |v: f32| (v * scale).round() / scale;
        let x = snap((rect.x + shown.move_x) * self.zoom);
        let y = snap((rect.y + shown.move_y) * self.zoom);
        let right = snap((rect.right() + shown.move_x) * self.zoom);
        let bottom = snap((rect.bottom() + shown.move_y) * self.zoom);
        Rect::new(x, y, right - x, bottom - y)
    }

    fn item(&mut self, index: usize, item: &Item, shown: &Shown) {
        let rect = self.place(item.rect, shown);
        let fade = |c: Color| c.with_alpha(c.a * item.opacity);
        if item.link != 0 {
            self.screen
                .links
                .push((rect.intersect(shown.clip), item.link));
        }
        match &item.look {
            Look::Box(look) => {
                self.paint_box(look, rect, item, shown, &fade);
            }
            Look::Image { index, radius } => {
                let Some(image) = self.picture(*index, rect) else {
                    return;
                };
                self.out.push(DrawCommand::Image {
                    image,
                    rect,
                    clip: shown.clip,
                    corner_radius: radius * self.zoom,
                    opacity: item.opacity,
                });
            }
            Look::Text(text) => {
                self.screen.texts.push(ShownText {
                    item: index,
                    rect,
                    clip: shown.clip,
                });
                self.text(text, item, shown, &fade);
            }
        }
    }

    /// A picture for `rect` on the screen.
    fn picture(&mut self, index: usize, rect: Rect) -> Option<Image> {
        let pixels = (rect.width * self.scale, rect.height * self.scale);
        let whole = |size: (f32, f32)| (size.0.round() as u32, size.1.round() as u32);
        let key = |size: (u32, u32)| Key {
            source: Source::Picture(index),
            size,
            tiles: (1, 1),
        };
        match self.pictures.get(index)? {
            Picture::Pixels(image) => {
                let natural = (image.width() as f32, image.height() as f32);
                let side =
                    |size: f32, natural: f32| size.round().clamp(1.0, natural).min(LARGEST_PICTURE);
                let wanted = (side(pixels.0, natural.0), side(pixels.1, natural.1));
                // The GPU blends four pixels, which is smooth down to about two thirds.
                let large = natural.0.max(natural.1) > LARGEST_PICTURE;
                if wanted.0 > natural.0 * 0.67 && wanted.1 > natural.1 * 0.67 && !large {
                    return Some(image.clone());
                }
                let (width, height) = whole(wanted);
                let make = || shrink(image, width, height);
                Some(self.cache.get(key((width, height)), make))
            }
            Picture::Drawing(drawing) => {
                let most = (MOST_DRAWN / (pixels.0 * pixels.1).max(1.0))
                    .sqrt()
                    .min(1.0);
                let side = |size: f32| (size * most).clamp(1.0, LARGEST_PICTURE);
                let wanted = whole((side(pixels.0), side(pixels.1)));
                let size = (rect.width / self.zoom, rect.height / self.zoom);
                let make = || drawing.render(size, wanted);
                Some(self.cache.get(key(wanted), make))
            }
        }
    }

    /// The images behind a box, from the last one up.
    fn backdrop(
        &mut self,
        look: &BoxLook,
        rect: Rect,
        item: &Item,
        shown: &Shown,
        fade: &dyn Fn(Color) -> Color,
    ) {
        let inset = |outer: Rect, edge: Edge| {
            let side = |i: usize| match edge {
                Edge::Border | Edge::Text => 0.0,
                Edge::Padding => look.border[i].0,
                Edge::Content => look.border[i].0 + look.padding[i],
            };
            let (left, top) = (side(LEFT), side(TOP));
            Rect::new(
                outer.x + left,
                outer.y + top,
                (outer.width - left - side(RIGHT)).max(0.0),
                (outer.height - top - side(BOTTOM)).max(0.0),
            )
        };
        let backdrop = &look.backdrop;
        for (i, image) in backdrop.images.iter().enumerate().rev() {
            let edge = of_layer(&backdrop.origins, i, Edge::Padding);
            let area = inset(look.around.unwrap_or(item.rect), edge);
            let clip = inset(item.rect, of_layer(&backdrop.clips, i, Edge::Border));
            let clip = self.place(clip, shown).intersect(shown.clip);
            let (natural, stretches) = match image {
                BackgroundImage::None => continue,
                BackgroundImage::Gradient(_) => ((area.width, area.height), true),
                BackgroundImage::Picture(address) => {
                    let Some(&index) = self.addresses.get(&**address) else {
                        continue;
                    };
                    let picture = &self.pictures[index];
                    (picture.size(), picture.fills())
                }
            };
            let auto = BackgroundSize::Sides(Size::Auto, Size::Auto);
            let wanted = of_layer(&backdrop.sizes, i, auto);
            let gradient = matches!(image, BackgroundImage::Gradient(_));
            let size = tile_size(
                wanted,
                natural,
                (area.width, area.height),
                stretches,
                gradient,
            );
            if size.0 <= 0.0 || size.1 <= 0.0 || clip.is_empty() {
                continue;
            }
            let at = of_layer(&backdrop.places, i, START);
            let first = Rect::new(
                area.x + at.0.of(area.width - size.0),
                area.y + at.1.of(area.height - size.1),
                size.0,
                size.1,
            );
            let mut tile = self.place(first, shown);
            let dot = 1.0 / self.scale;
            (tile.width, tile.height) = (tile.width.max(dot), tile.height.max(dot));
            let repeat = of_layer(&backdrop.repeats, i, (true, true));
            let radius = (look.radius * self.zoom).min(rect.width.min(rect.height) / 2.0);
            if radius > 0.0 {
                self.out.push(DrawCommand::PushClip {
                    rect,
                    corner_radius: radius,
                });
            }
            self.tiles(image, tile, clip, repeat, (item.opacity, fade));
            if radius > 0.0 {
                self.out.push(DrawCommand::PopClip);
            }
        }
    }

    /// Covers `clip` with an image whose first tile is at `tile`.
    fn tiles(
        &mut self,
        image: &BackgroundImage,
        tile: Rect,
        clip: Rect,
        repeat: (bool, bool),
        (opacity, fade): (f32, &dyn Fn(Color) -> Color),
    ) {
        // The first tile that can be seen, and how many there are from it.
        let range = |start: f32, size: f32, low: f32, high: f32, repeat: bool| {
            if !repeat {
                return (start, 1.0);
            }
            let start = start + ((low - start) / size).floor() * size;
            (start, ((high - start) / size).ceil().max(1.0))
        };
        let (x, across) = range(tile.x, tile.width, clip.x, clip.right(), repeat.0);
        let (y, down) = range(tile.y, tile.height, clip.y, clip.bottom(), repeat.1);
        if let BackgroundImage::Gradient(gradient) = image
            && let GradientShape::Linear(angle) = gradient.shape
            && angle.rem_euclid(90.0) == 0.0
            && across * down == 1.0
        {
            let whole = Rect::new(x, y, tile.width, tile.height);
            self.gradient(gradient, angle, whole, clip, fade);
            return;
        }
        let Some((key, mut picture)) = self.tile(image, tile) else {
            return;
        };
        let (mut across, mut down) = (across, down);
        let mut size = (tile.width, tile.height);
        let joined = |size: f32, count: f32| (TILES / size).floor().clamp(1.0, count) as u32;
        let join = (joined(size.0, across), joined(size.1, down));
        if across * down > 4.0 && join != (1, 1) {
            size = (size.0 * join.0 as f32, size.1 * join.1 as f32);
            let side = |size: f32| (size * self.scale).round().clamp(1.0, 2048.0) as u32;
            let pixels = (side(size.0), side(size.1));
            let key = Key {
                size: pixels,
                tiles: join,
                ..key
            };
            let make = || tiled(&picture, join, pixels);
            picture = self.cache.get(key, make);
            across = (across / join.0 as f32).ceil();
            down = (down / join.1 as f32).ceil();
        }
        for row in 0..down as usize {
            for column in 0..across as usize {
                self.out.push(DrawCommand::Image {
                    image: picture.clone(),
                    rect: Rect::new(
                        x + column as f32 * size.0,
                        y + row as f32 * size.1,
                        size.0,
                        size.1,
                    ),
                    clip,
                    corner_radius: 0.0,
                    opacity,
                });
            }
        }
    }

    /// One tile of a background as an image, with what it is known by.
    fn tile(&mut self, image: &BackgroundImage, rect: Rect) -> Option<(Key, Image)> {
        let key = |source: Source, size: (u32, u32)| Key {
            source,
            size,
            tiles: (1, 1),
        };
        match image {
            BackgroundImage::None => None,
            BackgroundImage::Picture(address) => {
                let &index = self.addresses.get(&**address)?;
                let image = self.picture(index, rect)?;
                let size = (image.width(), image.height());
                Some((key(Source::Picture(index), size), image))
            }
            BackgroundImage::Gradient(gradient) => {
                let side = |size: f32| (size * self.scale).round().clamp(1.0, LARGEST_GRADIENT);
                let (w, h) = (side(rect.width), side(rect.height));
                let source = Source::Gradient(std::rc::Rc::as_ptr(gradient) as usize);
                let key = key(source, (w as u32, h as u32));
                let size = (rect.width / self.zoom, rect.height / self.zoom);
                let make = || gradient_image(gradient, size, (w, h));
                Some((key, self.cache.get(key, make)))
            }
        }
    }

    fn paint_box(
        &mut self,
        look: &BoxLook,
        rect: Rect,
        item: &Item,
        shown: &Shown,
        fade: &dyn Fn(Color) -> Color,
    ) {
        let clip = shown.clip;
        let layered = look.backdrop.shows();
        let zoom = self.zoom;
        let radius = (look.radius * zoom)
            .min(rect.width.min(rect.height) / 2.0)
            .max(0.0);
        for s in look.shadows.iter().rev().filter(|s| !s.inset) {
            let grown = rect.outset(s.spread * zoom);
            let moved = Rect::new(
                grown.x + s.x * zoom,
                grown.y + s.y * zoom,
                grown.width,
                grown.height,
            );
            let corner_radius = if radius > 0.0 {
                (radius + s.spread * zoom).max(0.0)
            } else {
                0.0
            };
            self.out.push(DrawCommand::Shadow {
                rect: moved,
                clip,
                color: fade(s.color),
                corner_radius,
                blur: s.blur * zoom,
            });
        }
        let first = look.border[TOP];
        let plain = look.border.iter().all(|b| *b == first) && first.2 == Stroke::Solid;
        let width = |side: usize| self.line(look.border[side].0);
        let widths = [width(TOP), width(RIGHT), width(BOTTOM), width(LEFT)];
        if look.background.a > 0.0 || (plain && widths[TOP] > 0.0 && !layered) {
            let bordered = plain && !layered;
            self.out.push(DrawCommand::Rect {
                rect,
                clip,
                color: fade(look.background),
                corner_radius: radius,
                border_width: if bordered { widths[TOP] } else { 0.0 },
                border_color: fade(first.1),
            });
        }
        if layered {
            self.backdrop(look, rect, item, shown, fade);
        }
        for s in look.shadows.iter().filter(|s| s.inset) {
            self.out.push(DrawCommand::InsetShadow {
                rect,
                clip,
                color: fade(s.color),
                corner_radius: radius,
                offset: Point::new(s.x * zoom, s.y * zoom),
                blur: s.blur * zoom,
                spread: s.spread * zoom,
            });
        }
        if plain && layered && widths[TOP] > 0.0 {
            self.out.push(DrawCommand::Rect {
                rect,
                clip,
                color: Color::TRANSPARENT,
                corner_radius: radius,
                border_width: widths[TOP],
                border_color: fade(first.1),
            });
        } else if !plain {
            if radius > 0.0 {
                self.out.push(DrawCommand::PushClip {
                    rect,
                    corner_radius: radius,
                });
            }
            self.sides(look, rect, clip, widths, fade);
            if radius > 0.0 {
                self.out.push(DrawCommand::PopClip);
            }
        }
    }

    /// A line's width on the screen: whole pixels, and at least one.
    fn line(&self, width: f32) -> f32 {
        if width <= 0.0 {
            return 0.0;
        }
        (width * self.zoom * self.scale).round().max(1.0) / self.scale
    }

    fn sides(
        &mut self,
        look: &BoxLook,
        rect: Rect,
        clip: Rect,
        widths: [f32; 4],
        fade: &dyn Fn(Color) -> Color,
    ) {
        for side in [TOP, RIGHT, BOTTOM, LEFT] {
            let w = widths[side];
            if w <= 0.0 {
                continue;
            }
            let line = match side {
                TOP => Rect::new(rect.x, rect.y, rect.width, w),
                BOTTOM => Rect::new(rect.x, rect.bottom() - w, rect.width, w),
                LEFT => Rect::new(rect.x, rect.y, w, rect.height),
                _ => Rect::new(rect.right() - w, rect.y, w, rect.height),
            };
            let (_, color, stroke) = look.border[side];
            self.stroke(
                line,
                clip,
                matches!(side, TOP | BOTTOM),
                stroke,
                fade(color),
            );
        }
    }

    fn stroke(&mut self, line: Rect, clip: Rect, across: bool, stroke: Stroke, color: Color) {
        let w = if across { line.height } else { line.width };
        match stroke {
            Stroke::Double if w * self.scale >= 3.0 => {
                let third = (w * self.scale / 3.0).round().max(1.0) / self.scale;
                let mut second = line;
                let mut first = line;
                if across {
                    (first.height, second.height) = (third, third);
                    second.y = line.bottom() - third;
                } else {
                    (first.width, second.width) = (third, third);
                    second.x = line.right() - third;
                }
                self.fill(first, clip, color, 0.0);
                self.fill(second, clip, color, 0.0);
            }
            Stroke::Solid | Stroke::Double => self.fill(line, clip, color, 0.0),
            Stroke::Dashed | Stroke::Dotted => {
                let dash = if stroke == Stroke::Dotted { w } else { w * 3.0 };
                let step = if stroke == Stroke::Dotted {
                    w * 2.0
                } else {
                    w * 5.0
                };
                let step = step.max(2.0 / self.scale);
                let (start, length, seen) = if across {
                    (line.x, line.width, (clip.x, clip.right()))
                } else {
                    (line.y, line.height, (clip.y, clip.bottom()))
                };
                let mut at = ((seen.0 - start) / step).floor().max(0.0) * step;
                while at < length && start + at < seen.1 {
                    let size = dash.min(length - at);
                    let piece = if across {
                        Rect::new(line.x + at, line.y, size, w)
                    } else {
                        Rect::new(line.x, line.y + at, w, size)
                    };
                    let radius = if stroke == Stroke::Dotted {
                        w / 2.0
                    } else {
                        0.0
                    };
                    self.fill(piece, clip, color, radius);
                    at += step;
                }
            }
        }
    }

    fn fill(&mut self, rect: Rect, clip: Rect, color: Color, corner_radius: f32) {
        self.out.push(DrawCommand::Rect {
            rect,
            clip,
            color,
            corner_radius,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        });
    }

    /// Bands of color, for a gradient that runs along an axis.
    fn gradient(
        &mut self,
        gradient: &Gradient,
        angle: f32,
        rect: Rect,
        clip: Rect,
        fade: &dyn Fn(Color) -> Color,
    ) {
        let (sin, cos) = angle.to_radians().sin_cos();
        let down = cos.abs() >= sin.abs();
        let forward = if down { cos < 0.0 } else { sin > 0.0 };
        let length = if down { rect.height } else { rect.width };
        let stops = gradient.places(length / self.zoom);
        let bands = (length * self.scale / 2.0).clamp(1.0, MOST_BANDS).floor();
        let scale = self.scale;
        let snap = |v: f32| (v * scale).round() / scale;
        for i in 0..bands as usize {
            let (from, to) = (i as f32 / bands, (i + 1) as f32 / bands);
            let place = (from + to) / 2.0;
            let color = color_at(&stops, if forward { place } else { 1.0 - place });
            let (from, to) = (snap(from * length), snap(to * length));
            let band = if down {
                Rect::new(rect.x, rect.y + from, rect.width, to - from)
            } else {
                Rect::new(rect.x + from, rect.y, to - from, rect.height)
            };
            if !band.intersect(clip).is_empty() {
                self.fill(band, clip, fade(color), 0.0);
            }
        }
    }

    fn text(&mut self, text: &TextLook, item: &Item, shown: &Shown, fade: &dyn Fn(Color) -> Color) {
        let size = text.size * self.zoom;
        let scale = self.scale;
        let snap = |v: f32| (v * scale).round() / scale;
        let baseline = snap((text.baseline + shown.move_y) * self.zoom);
        let left = (item.rect.x + shown.move_x) * self.zoom;
        let (from, to) = (
            self.selection.0.max(text.start),
            self.selection.1.min(text.end),
        );
        if from < to {
            let x0 = left + x_of(self.layout, self.fonts, text, from) * self.zoom;
            let x1 = left + x_of(self.layout, self.fonts, text, to) * self.zoom;
            let (top, height) = (item.rect.y + shown.move_y, item.rect.height);
            let rect = Rect::new(x0, snap(top * self.zoom), x1 - x0, height * self.zoom);
            self.fill(rect, shown.clip, self.selection_color, 0.0);
        }
        let color = fade(text.color);
        let mut x = left;
        for c in self.layout.text[text.start..text.end].chars() {
            let glyph = self.fonts.glyph(text.face, c);
            let mut advance = glyph.advance * size + text.spacing * self.zoom;
            if c == ' ' {
                advance += text.word_spacing * self.zoom;
            }
            if let Some(id) = glyph.id
                && x + 2.0 * size > shown.clip.x
                && x - size < shown.clip.right()
            {
                let mut draw = |x: f32| {
                    self.out.push(DrawCommand::Glyph {
                        font: glyph.font,
                        glyph: id,
                        size,
                        origin: Point::new(x, baseline),
                        color,
                        clip: shown.clip,
                    });
                };
                draw(x);
                if text.face.thicken {
                    draw(x + size * 0.03);
                }
            }
            x += advance;
        }
        let line = self.line(text.size / 16.0);
        let decoration = text.decoration;
        for (drawn, y) in [
            (decoration.underline, baseline + size * 0.12),
            (decoration.strike, baseline - size * 0.28),
            (decoration.overline, baseline - size * 0.9),
        ] {
            if drawn {
                let rect = Rect::new(left, snap(y), x - left, line);
                self.fill(rect, shown.clip, fade(text.decoration_color), 0.0);
            }
        }
    }
}

/// Whether a line without area, such as a collapsed box, is still in view.
fn thin(rect: Rect, clip: Rect) -> bool {
    rect.is_empty()
        && rect.right() >= clip.x
        && rect.x <= clip.right()
        && rect.bottom() >= clip.y
        && rect.y <= clip.bottom()
}

/// The size of one tile, for an image of its own size `natural` in `area`. A gradient has none, and
/// some drawings have only a shape and `fill` the area.
fn tile_size(
    wanted: BackgroundSize,
    natural: (f32, f32),
    area: (f32, f32),
    fills: bool,
    gradient: bool,
) -> (f32, f32) {
    let ratio = (area.0 / natural.0.max(1e-3), area.1 / natural.1.max(1e-3));
    let scaled = |by: f32| (natural.0 * by, natural.1 * by);
    match wanted {
        BackgroundSize::Cover => scaled(ratio.0.max(ratio.1)),
        BackgroundSize::Contain => scaled(ratio.0.min(ratio.1)),
        BackgroundSize::Sides(w, h) => match (w.of(area.0), h.of(area.1)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) if gradient => (w, area.1),
            (None, Some(h)) if gradient => (area.0, h),
            (Some(w), None) => (w, natural.1 * w / natural.0.max(1e-3)),
            (None, Some(h)) => (natural.0 * h / natural.1.max(1e-3), h),
            (None, None) if fills => scaled(ratio.0.min(ratio.1)),
            (None, None) => natural,
        },
    }
}

/// A gradient for a box of `size`, in an image of `pixels`.
fn gradient_image(gradient: &Gradient, size: (f32, f32), pixels: (f32, f32)) -> Image {
    let mut back = Matrix::place(0.0, 0.0, size.0 / pixels.0, size.1 / pixels.1);
    let (run, length) = match gradient.shape {
        GradientShape::Linear(angle) => {
            let (from, to) = Gradient::line(angle, size);
            let length = (to.x - from.x).hypot(to.y - from.y);
            (Run::Linear { from, to }, length)
        }
        GradientShape::Radial { circle, center } => {
            let center = Point::new(center.0.of(size.0), center.1.of(size.1));
            let far = (
                center.x.max(size.0 - center.x).max(1e-3),
                center.y.max(size.1 - center.y).max(1e-3),
            );
            let mut radius = far.0.hypot(far.1);
            if !circle {
                radius = far.0 * std::f32::consts::SQRT_2;
                let squeeze = Matrix::place(0.0, 0.0, 1.0, far.0 / far.1);
                back = squeeze.after(&back);
            }
            let middle = if circle {
                center
            } else {
                Point::new(center.x, center.y * far.0 / far.1)
            };
            let run = Run::Radial {
                center: middle,
                focus: middle,
                inner: 0.0,
                radius,
            };
            (run, radius)
        }
    };
    let shade = Shade::Gradient {
        back,
        run,
        spread: Spread::Pad,
        table: table(&gradient.places(length)),
    };
    shade.image(pixels.0 as usize, pixels.1 as usize)
}

fn color_at(stops: &[(f32, Color)], place: f32) -> Color {
    let after = stops
        .iter()
        .position(|s| s.0 >= place)
        .unwrap_or(stops.len() - 1);
    let (to, end) = stops[after];
    let (from, start) = stops[after.saturating_sub(1)];
    if to <= from {
        return end;
    }
    start.lerp(end, ((place - from) / (to - from)).clamp(0.0, 1.0))
}

/// How far into the line byte `index` of the text is, in the page's pixels.
fn x_of(layout: &Layout, fonts: &mut Fonts, text: &TextLook, index: usize) -> f32 {
    let mut x = 0.0;
    for c in layout.text[text.start..index.clamp(text.start, text.end)].chars() {
        x += advance(fonts, text, c);
    }
    x
}

fn advance(fonts: &mut Fonts, text: &TextLook, c: char) -> f32 {
    let spaces = if c == ' ' { text.word_spacing } else { 0.0 };
    fonts.advance(text.face, c) * text.size + text.spacing + spaces
}

/// The byte of the text whose left edge is closest to `x`, counted from the start of the line.
pub(crate) fn index_at(layout: &Layout, fonts: &mut Fonts, text: &TextLook, x: f32) -> usize {
    let mut left = 0.0;
    for (i, c) in layout.text[text.start..text.end].char_indices() {
        let width = advance(fonts, text, c);
        if x < left + width / 2.0 {
            return text.start + i;
        }
        left += width;
    }
    text.end
}

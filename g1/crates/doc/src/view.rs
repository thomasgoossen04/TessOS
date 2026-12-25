//! `DocumentView`: a document in a `g1-ui` view. It keeps the layout until the size, the look or
//! the zoom changes, paints what is visible and handles scrolling, links and selection.

use g1_core::HashMap;
use g1_ui::{
    Color, Cursor, Cx, DrawCommand, Element, ElementId, InputEvent, Key, KeyPress, Point, Rect,
    Theme, canvas,
};

use crate::css::Media;
use crate::document::Document;
use crate::fonts::Fonts;
use crate::html::NodeId;
use crate::image::Picture;
use crate::layout::Look as ItemLook;
use crate::layout::boxes::{BoxTree, Source, Target, build};
use crate::layout::{GroupKind, Layout, layout};
use crate::paint::{Cache, Painter, Screen, chunks, index_at};
use crate::style::{Sheets, StyleTree, Watched, compute};

const LINE_SCROLL: f32 = 40.0;
const DOUBLE_CLICK: f64 = 0.4;
const THUMB: f32 = 6.0;
/// How wide the strip is in which the mouse takes hold of a scroll bar.
const THUMB_GRAB: f32 = 12.0;

/// Whose colors and fonts a document is shown in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// The page's own, on white where it says nothing.
    #[default]
    Page,
    /// The app's theme, in one readable column; the page's styles are left out.
    Reader,
}

/// Shows a [`Document`]. Keep one for as long as the document is open.
pub struct DocumentView {
    pub look: Look,
    /// How large the page is drawn; it is laid out again to fit the width.
    pub zoom: f32,
    document: Document,
    fonts: Fonts,
    styled: Option<Styled>,
    laid_out: Option<LaidOut>,
    screen: Screen,
    cache: Cache,
    /// The page's pictures, and after them the drawings in it.
    pictures: Vec<Picture>,
    scroll: (f32, f32),
    offsets: HashMap<u32, (f32, f32)>,
    toggled: Vec<NodeId>,
    /// Where the selection started and where it ends, in the layout's text.
    selection: (usize, usize),
    drag: Drag,
    last_press: (f64, usize),
    hovered: u32,
    pressed: u32,
    link: Option<String>,
    target: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Drag {
    #[default]
    None,
    /// Selecting from this byte of the text; words are kept whole after a double click.
    Text { from: (usize, usize), words: bool },
    /// Moving a scroll bar: its owner, direction, and how far into the thumb it is held.
    Thumb { owner: u32, down: bool, held: f32 },
}

struct Styled {
    look: Look,
    /// The reader's rules, made for this theme.
    reader: Option<(Theme, Sheets)>,
    media: Media,
    watched: Watched,
    styles: StyleTree,
}

struct LaidOut {
    size: (f32, f32),
    layout: Layout,
    targets: Vec<Target>,
    chunks: Vec<(f32, f32)>,
}

/// A scroll bar: 0 or a group, which way it goes, its track and how much there is to scroll.
struct Bar {
    owner: u32,
    down: bool,
    track: Rect,
    thumb: Rect,
    most: f32,
}

impl DocumentView {
    pub fn new(document: Document) -> DocumentView {
        DocumentView {
            look: Look::Page,
            zoom: 1.0,
            document,
            fonts: Fonts::default(),
            styled: None,
            laid_out: None,
            screen: Screen::default(),
            cache: Cache::default(),
            pictures: Vec::new(),
            scroll: (0.0, 0.0),
            offsets: HashMap::default(),
            toggled: Vec::new(),
            selection: (0, 0),
            drag: Drag::None,
            last_press: (f64::MIN, 0),
            hovered: 0,
            pressed: 0,
            link: None,
            target: None,
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Shows another document from its top, with the same look and zoom.
    pub fn set_document(&mut self, document: Document) {
        *self = DocumentView {
            look: self.look,
            zoom: self.zoom,
            fonts: std::mem::take(&mut self.fonts),
            ..DocumentView::new(document)
        };
    }

    /// Shows a changed version of the document, such as after its file was saved. The text at the
    /// top stays where it was.
    pub fn update_document(&mut self, document: Document) {
        *self = DocumentView {
            laid_out: self.laid_out.take(),
            scroll: self.scroll,
            look: self.look,
            zoom: self.zoom,
            fonts: std::mem::take(&mut self.fonts),
            ..DocumentView::new(document)
        };
    }

    /// The address of a link that was clicked since the last call, as the page gives it. Links to
    /// a place in the page itself scroll there and are not reported.
    pub fn take_link(&mut self) -> Option<String> {
        self.link.take()
    }

    /// The address of the link under the mouse, such as for a status bar.
    pub fn hovered_link(&self) -> Option<&str> {
        match self.target_of(self.hovered)? {
            Target::Url(url) => Some(url),
            Target::Toggle(_) => None,
        }
    }

    pub fn selected_text(&self) -> &str {
        let (from, to) = self.selected();
        let text = self.laid_out.as_ref().map_or("", |l| &l.layout.text);
        text.get(from..to).unwrap_or("").trim_end_matches('\n')
    }

    /// Scrolls to the element with this `id` or `name` in the next frame.
    pub fn scroll_to(&mut self, name: &str) {
        self.target = Some(name.to_owned());
    }

    /// The document as an element that fills the space its parent gives it. Call it in every
    /// frame the document is visible.
    pub fn view(&mut self, cx: &mut Cx, id: &str) -> Element {
        let id = ElementId::new(id);
        let element = |commands, cursor| {
            let canvas = canvas(commands).id(id).interactive().focusable();
            canvas.cursor(cursor).grow(1.0)
        };
        let Some(area) = cx.rect_of(id).filter(|r| r.width > 0.0 && r.height > 0.0) else {
            cx.request_redraw();
            return element(Vec::new(), Cursor::Default);
        };
        let zoom = if self.zoom.is_finite() {
            self.zoom.clamp(0.1, 10.0)
        } else {
            1.0
        };
        self.refresh(cx.theme(), (area.width / zoom, area.height / zoom));
        if self.handle_input(cx, id, area, zoom) {
            self.refresh(cx.theme(), (area.width / zoom, area.height / zoom));
        }
        if let Some(name) = self.target.take() {
            self.go_to(&name);
        }
        self.limit_scroll();
        let commands = self.paint(cx, area, zoom);
        let cursor = match (self.hovered, self.over_text(cx, area)) {
            (1.., _) => Cursor::Pointer,
            (0, true) => Cursor::Text,
            (0, false) => Cursor::Default,
        };
        element(commands, cursor)
    }

    /// Computes the styles and the layout again where something they depend on has changed.
    fn refresh(&mut self, theme: Theme, size: (f32, f32)) {
        let media = Media {
            width: size.0,
            height: size.1,
            dark: theme.dark,
        };
        let fresh = self.styled.as_ref().is_some_and(|s| {
            let sheets = s.reader.as_ref().map_or(&self.document.sheets, |r| &r.1);
            let same_theme = s.reader.as_ref().is_none_or(|r| r.0 == theme);
            s.look == self.look
                && same_theme
                && (s.media == media
                    || s.watched.viewport.is_none_or(|v| v == size)
                        && s.watched.media == sheets.media(&media))
        });
        if !fresh {
            let reader = (self.look == Look::Reader)
                .then(|| Sheets::reader(&reader_sheet(&theme)))
                .map(|sheets| (theme, sheets));
            let sheets = reader.as_ref().map_or(&self.document.sheets, |r| &r.1);
            let (styles, watched) = compute(
                &self.document.dom,
                sheets,
                &mut self.fonts,
                &media,
                &self.document.pictures,
            );
            let drawings = styles.drawings.iter().cloned().map(Picture::Drawing);
            self.pictures.clone_from(&self.document.pictures.list);
            self.pictures.extend(drawings);
            self.cache = Cache::default();
            self.styled = Some(Styled {
                look: self.look,
                reader,
                media,
                watched,
                styles,
            });
            self.keep_place(|view| view.lay_out(size));
            return;
        }
        if let Some(styled) = &mut self.styled {
            styled.media = media;
        }
        if self.laid_out.as_ref().is_none_or(|l| l.size != size) {
            self.keep_place(|view| view.lay_out(size));
        }
    }

    fn lay_out(&mut self, size: (f32, f32)) {
        let Some(styled) = &self.styled else { return };
        let BoxTree { boxes, targets } = build(Source {
            dom: &self.document.dom,
            styles: &styled.styles,
            images: &self.document.pictures.shown,
            pictures: &self.pictures,
            toggled: &self.toggled,
        });
        let layout = layout(&boxes, &mut self.fonts, size);
        self.offsets.clear();
        self.cache.forget_gradients();
        self.laid_out = Some(LaidOut {
            size,
            chunks: chunks(&layout),
            layout,
            targets,
        });
    }

    /// Runs `change`, then scrolls so that the text that was at the top still is.
    fn keep_place(&mut self, change: impl FnOnce(&mut DocumentView)) {
        let texts = |l: &LaidOut| -> Vec<(usize, f32)> {
            let items = l.layout.items.iter().filter(|i| i.group == 0);
            let texts = items.filter_map(|item| match &item.look {
                ItemLook::Text(text) => Some((text.start, item.rect.y)),
                _ => None,
            });
            texts.collect()
        };
        let top = self.scroll.1;
        let before = self.laid_out.as_ref().filter(|_| top > 0.0).and_then(|l| {
            let first = texts(l).into_iter().find(|&(_, y)| y >= top)?;
            Some((first, l.layout.text.len()))
        });
        change(self);
        let (Some(((start, y), length)), Some(after)) = (before, &self.laid_out) else {
            return;
        };
        if after.layout.text.len() != length {
            self.selection = (0, 0);
        }
        let found = texts(after).into_iter().rev().find(|&(s, _)| s <= start);
        if let Some((_, moved)) = found {
            self.scroll.1 = top + moved - y;
        }
    }

    fn page_size(&self) -> (f32, f32) {
        let layout = self.laid_out.as_ref().map(|l| &l.layout);
        layout.map_or((0.0, 0.0), |l| (l.width, l.height))
    }

    fn view_size(&self) -> (f32, f32) {
        self.styled
            .as_ref()
            .map_or((0.0, 0.0), |s| (s.media.width, s.media.height))
    }

    fn limit_scroll(&mut self) {
        let (page, view) = (
            self.page_size(),
            self.laid_out.as_ref().map_or((0.0, 0.0), |l| l.size),
        );
        self.scroll.0 = self.scroll.0.min(page.0 - view.0).max(0.0);
        self.scroll.1 = self.scroll.1.min(page.1 - view.1).max(0.0);
    }

    fn go_to(&mut self, name: &str) {
        if name.is_empty() || name == "top" {
            self.scroll.1 = 0.0;
        }
        let named = |id: NodeId| {
            self.document.dom.element(id).is_some_and(|e| {
                e.attribute("id") == Some(name) || e.attribute("name") == Some(name)
            })
        };
        let Some(laid_out) = &self.laid_out else {
            return;
        };
        let mut anchors = laid_out.layout.anchors.iter();
        if let Some(&(_, y)) = anchors.find(|(id, _)| named(*id)) {
            self.scroll.1 = y;
        }
    }

    fn target_of(&self, link: u32) -> Option<&Target> {
        let index = (link as usize).checked_sub(1)?;
        self.laid_out.as_ref()?.targets.get(index)
    }

    /// Handles the frame's input; true when the page has to be laid out again.
    fn handle_input(&mut self, cx: &mut Cx, id: ElementId, area: Rect, zoom: f32) -> bool {
        let mouse = cx.mouse_position();
        let mouse = Point::new(mouse.x - area.x, mouse.y - area.y);
        let hovered = cx.is_hovered(id);
        self.hovered = 0;
        if hovered || cx.is_pressed(id) {
            let mut links = self.screen.links.iter().rev();
            let link = links.find(|(rect, _)| rect.contains(mouse)).map(|l| l.1);
            self.hovered = link.filter(|_| self.drag == Drag::None).unwrap_or(0);
        }
        if hovered && !cx.modifiers().ctrl {
            for event in cx.events() {
                if let InputEvent::Scroll { x, y } = event {
                    let sideways = cx.modifiers().shift && x == 0.0;
                    let (x, y) = if sideways { (y, 0.0) } else { (x, y) };
                    let by = (-x * LINE_SCROLL / zoom, -y * LINE_SCROLL / zoom);
                    self.scroll_by(mouse, by);
                }
            }
        }
        if cx.focused() == id {
            for press in cx.key_presses() {
                self.key(cx, press);
            }
        }
        if cx.just_pressed() == id {
            self.press(cx, mouse, zoom);
        }
        if cx.mouse_down() {
            self.drag_to(cx, mouse, zoom);
            return false;
        }
        let still = match self.drag {
            Drag::Text { from, .. } => self.selection == from,
            _ => true,
        };
        let clicked = cx.is_clicked(id) && still;
        self.drag = Drag::None;
        let pressed = std::mem::take(&mut self.pressed);
        if clicked && pressed != 0 {
            return self.follow(pressed, mouse);
        }
        false
    }

    fn follow(&mut self, link: u32, mouse: Point) -> bool {
        let mut links = self.screen.links.iter().rev();
        let released = links.find(|(rect, _)| rect.contains(mouse)).map(|l| l.1);
        if released != Some(link) {
            return false;
        }
        match self.target_of(link).cloned() {
            Some(Target::Url(url)) => {
                if let Some(name) = url.strip_prefix('#') {
                    self.target = Some(name.to_owned());
                } else if !url.to_ascii_lowercase().starts_with("javascript:") {
                    self.link = Some(url);
                }
                false
            }
            Some(Target::Toggle(details)) => {
                match self.toggled.iter().position(|&id| id == details) {
                    Some(at) => {
                        self.toggled.swap_remove(at);
                    }
                    None => self.toggled.push(details),
                }
                self.selection = (0, 0);
                self.laid_out = None;
                true
            }
            None => false,
        }
    }

    /// Scrolls the innermost part under the mouse that can still go that way, or the page.
    fn scroll_by(&mut self, mouse: Point, (x, y): (f32, f32)) {
        let mut taken = (false, false);
        if let Some(laid_out) = &self.laid_out {
            for (i, group) in laid_out.layout.groups.iter().enumerate().rev() {
                let GroupKind::Scroll(width, height) = group.kind else {
                    continue;
                };
                let index = i as u32 + 1;
                let shown = self.screen.groups.get(i + 1);
                if !shown.is_some_and(|s| s.clip.contains(mouse)) {
                    continue;
                }
                let offset = self.offsets.entry(index).or_default();
                let next = (
                    (offset.0 + x).clamp(0.0, (width - group.rect.width).max(0.0)),
                    (offset.1 + y).clamp(0.0, (height - group.rect.height).max(0.0)),
                );
                if !taken.0 && next.0 != offset.0 {
                    (offset.0, taken.0) = (next.0, true);
                }
                if !taken.1 && next.1 != offset.1 {
                    (offset.1, taken.1) = (next.1, true);
                }
            }
        }
        if !taken.0 {
            self.scroll.0 += x;
        }
        if !taken.1 {
            self.scroll.1 += y;
        }
    }

    fn key(&mut self, cx: &mut Cx, press: KeyPress) {
        let m = press.modifiers;
        if m.ctrl || m.meta {
            match press.key {
                Key::C | Key::Insert if !self.selected_text().is_empty() => {
                    cx.set_clipboard(self.selected_text());
                }
                Key::A => {
                    let length = self.laid_out.as_ref().map_or(0, |l| l.layout.text.len());
                    self.selection = (0, length);
                }
                Key::Home => self.scroll.1 = 0.0,
                Key::End => self.scroll.1 = f32::MAX,
                _ => {}
            }
            return;
        }
        if m.alt {
            return;
        }
        let page = (self.view_size().1 - LINE_SCROLL).max(LINE_SCROLL);
        match press.key {
            Key::Up => self.scroll.1 -= LINE_SCROLL,
            Key::Down => self.scroll.1 += LINE_SCROLL,
            Key::Left => self.scroll.0 -= LINE_SCROLL,
            Key::Right => self.scroll.0 += LINE_SCROLL,
            Key::PageUp => self.scroll.1 -= page,
            Key::PageDown => self.scroll.1 += page,
            Key::Space if m.shift => self.scroll.1 -= page,
            Key::Space => self.scroll.1 += page,
            Key::Home => self.scroll.1 = 0.0,
            Key::End => self.scroll.1 = f32::MAX,
            Key::Escape => self.selection.1 = self.selection.0,
            _ => {}
        }
        self.limit_scroll();
    }

    fn press(&mut self, cx: &Cx, mouse: Point, zoom: f32) {
        let grab = |bar: &Bar| {
            let side = THUMB_GRAB - THUMB;
            let t = bar.thumb;
            let strip = if bar.down {
                Rect::new(t.x - side, t.y, t.width + side, t.height)
            } else {
                Rect::new(t.x, t.y - side, t.width, t.height + side)
            };
            strip.contains(mouse)
        };
        if let Some(bar) = self.bars(zoom).into_iter().rev().find(grab) {
            let held = if bar.down {
                mouse.y - bar.thumb.y
            } else {
                mouse.x - bar.thumb.x
            };
            self.drag = Drag::Thumb {
                owner: bar.owner,
                down: bar.down,
                held,
            };
            return;
        }
        self.pressed = self.hovered;
        let Some(at) = self.text_at(mouse, zoom) else {
            self.selection = (0, 0);
            return;
        };
        let (time, last) = self.last_press;
        let words = cx.time() - time < DOUBLE_CLICK && last == at;
        self.last_press = (cx.time(), at);
        if cx.modifiers().shift {
            self.drag = Drag::Text {
                from: (self.selection.0, self.selection.0),
                words: false,
            };
            self.selection.1 = at;
            return;
        }
        let from = if words { self.word_at(at) } else { (at, at) };
        self.selection = from;
        self.drag = Drag::Text { from, words };
    }

    fn drag_to(&mut self, cx: &mut Cx, mouse: Point, zoom: f32) {
        match self.drag {
            Drag::None => {}
            Drag::Thumb { owner, down, held } => {
                let bars = self.bars(zoom);
                let Some(bar) = bars.iter().find(|b| b.owner == owner && b.down == down) else {
                    return;
                };
                let (at, start, room) = if down {
                    (mouse.y, bar.track.y, bar.track.height - bar.thumb.height)
                } else {
                    (mouse.x, bar.track.x, bar.track.width - bar.thumb.width)
                };
                let to = ((at - held - start) / room.max(1.0)).clamp(0.0, 1.0) * bar.most;
                let offset = match owner {
                    0 => &mut self.scroll,
                    _ => self.offsets.entry(owner).or_default(),
                };
                if down {
                    offset.1 = to;
                } else {
                    offset.0 = to;
                }
            }
            Drag::Text { from, words } => {
                let height = self.view_size().1 * zoom;
                let past = if mouse.y < 0.0 {
                    mouse.y
                } else {
                    (mouse.y - height).max(0.0)
                };
                if past != 0.0 {
                    self.scroll.1 += past * 6.0 * cx.delta_time().min(0.05) / zoom;
                    self.limit_scroll();
                    cx.request_redraw();
                }
                let Some(at) = self.text_at(mouse, zoom) else {
                    return;
                };
                let to = if words { self.word_at(at) } else { (at, at) };
                self.selection = if at < from.0 {
                    (from.1, to.0)
                } else {
                    (from.0, to.1.max(from.1))
                };
            }
        }
    }

    /// The place in the text closest to a point on the screen.
    fn text_at(&mut self, mouse: Point, zoom: f32) -> Option<usize> {
        let layout = &self.laid_out.as_ref()?.layout;
        let away = |low: f32, high: f32, at: f32| (low - at).max(at - high).max(0.0);
        let distance = |r: Rect| {
            let down = away(r.y, r.bottom(), mouse.y);
            (down, away(r.x, r.right(), mouse.x))
        };
        let texts = self.screen.texts.iter();
        let visible = texts.filter(|t| !t.rect.intersect(t.clip).is_empty());
        let nearest = visible.min_by(|a, b| {
            let (a, b) = (distance(a.rect), distance(b.rect));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
        let ItemLook::Text(text) = &layout.items[nearest.item].look else {
            return None;
        };
        let x = (mouse.x - nearest.rect.x) / zoom;
        Some(index_at(layout, &mut self.fonts, text, x))
    }

    fn word_at(&self, at: usize) -> (usize, usize) {
        let text = self.laid_out.as_ref().map_or("", |l| &l.layout.text);
        let in_word = |c: char| c.is_alphanumeric() || c == '_';
        let start = text[..at]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| in_word(c))
            .last();
        let end = text[at..].find(|c| !in_word(c)).unwrap_or(text.len() - at);
        (start.map_or(at, |(i, _)| i), at + end)
    }

    fn selected(&self) -> (usize, usize) {
        let (a, b) = self.selection;
        (a.min(b), a.max(b))
    }

    fn over_text(&self, cx: &Cx, area: Rect) -> bool {
        let mouse = cx.mouse_position();
        let mouse = Point::new(mouse.x - area.x, mouse.y - area.y);
        let mut texts = self.screen.texts.iter();
        matches!(self.drag, Drag::Text { .. })
            || texts.any(|t| t.rect.intersect(t.clip).contains(mouse))
    }

    /// The scroll bars of the page and of the parts of it that scroll, as last painted.
    fn bars(&self, zoom: f32) -> Vec<Bar> {
        let Some(laid_out) = &self.laid_out else {
            return Vec::new();
        };
        let view = self.view_size();
        let whole = Rect::new(0.0, 0.0, view.0 * zoom, view.1 * zoom);
        let page = self.page_size();
        let mut out = Vec::new();
        let mut add =
            |owner: u32, clip: Rect, content: (f32, f32), size: (f32, f32), at: (f32, f32)| {
                for (down, content, size, at) in [
                    (true, content.1, size.1, at.1),
                    (false, content.0, size.0, at.0),
                ] {
                    let track = if down {
                        Rect::new(clip.right() - THUMB - 2.0, clip.y, THUMB, clip.height)
                    } else {
                        Rect::new(clip.x, clip.bottom() - THUMB - 2.0, clip.width, THUMB)
                    };
                    let length = if down { track.height } else { track.width };
                    let most = content - size;
                    if most <= 0.5 || length < 24.0 {
                        continue;
                    }
                    let thumb = (length * size / content).clamp(20.0, length);
                    let start = (at / most).clamp(0.0, 1.0) * (length - thumb);
                    let thumb = if down {
                        Rect::new(track.x, track.y + start, THUMB, thumb)
                    } else {
                        Rect::new(track.x + start, track.y, thumb, THUMB)
                    };
                    out.push(Bar {
                        owner,
                        down,
                        track,
                        thumb,
                        most,
                    });
                }
            };
        for (i, group) in laid_out.layout.groups.iter().enumerate() {
            let (GroupKind::Scroll(width, height), Some(shown)) =
                (&group.kind, self.screen.groups.get(i + 1))
            else {
                continue;
            };
            if shown.clip.is_empty() {
                continue;
            }
            let index = i as u32 + 1;
            let at = self.offsets.get(&index).copied().unwrap_or_default();
            let size = (group.rect.width, group.rect.height);
            add(index, shown.clip, (*width, *height), size, at);
        }
        add(0, whole, page, view, self.scroll);
        out
    }

    fn paint(&mut self, cx: &Cx, area: Rect, zoom: f32) -> Vec<DrawCommand> {
        let theme = cx.theme();
        let Some(laid_out) = &self.laid_out else {
            return Vec::new();
        };
        let view = Rect::new(0.0, 0.0, area.width, area.height);
        let own = laid_out.layout.background;
        let behind = match self.look {
            Look::Page => Color::WHITE,
            Look::Reader => theme.background,
        };
        let fill = |color: Color, rect: Rect, corner_radius: f32| DrawCommand::Rect {
            rect,
            clip: view,
            color,
            corner_radius,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        };
        let mut out = vec![fill(behind, view, 0.0)];
        if own.a > 0.0 {
            out.push(fill(own, view, 0.0));
        }
        let (from, to) = self.selected();
        let mut painter = Painter {
            layout: &laid_out.layout,
            chunks: &laid_out.chunks,
            fonts: &mut self.fonts,
            pictures: &self.pictures,
            addresses: &self.document.pictures.addresses,
            cache: &mut self.cache,
            zoom,
            scale: cx.scale(),
            size: (area.width, area.height),
            selection: (from, to),
            selection_color: match self.look {
                Look::Page => Color::hex(0x3390FF).with_alpha(0.35),
                Look::Reader => theme.selection,
            },
            out,
            screen: Screen::default(),
        };
        painter.paint(self.scroll, &self.offsets);
        let mut out = painter.out;
        self.screen = painter.screen;
        for bar in self.bars(zoom) {
            let held = matches!(self.drag, Drag::Thumb { owner, down, .. } if (owner, down) == (bar.owner, bar.down));
            let gray = Color::hex(0x7F7F7F).with_alpha(if held { 0.8 } else { 0.5 });
            out.push(fill(gray, bar.thumb, THUMB / 2.0));
        }
        out
    }
}

fn css_color(c: Color) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
    format!("rgba({},{},{},{})", byte(c.r), byte(c.g), byte(c.b), c.a)
}

/// The rules of the reader's look, in the colors of `theme`.
fn reader_sheet(theme: &Theme) -> String {
    let [text, muted, accent, border, control] = [
        theme.text,
        theme.text_muted,
        theme.accent,
        theme.border_strong,
        theme.control,
    ]
    .map(css_color);
    format!(
        "html {{ color: {text}; font: 16px/1.6 system-ui }}
        body {{ max-width: 720px; margin: 0 auto; padding: 24px }}
        a:link {{ color: {accent} }}
        h1, h2, h3, h4, h5, h6 {{ line-height: 1.25; margin: 1.4em 0 0.5em }}
        img, video, iframe, canvas, svg {{ max-width: 100%; height: auto }}
        pre {{ background: {control}; padding: 12px; border-radius: 6px; overflow: auto; line-height: 1.45 }}
        code, kbd, samp {{ background: {control}; padding: 1px 4px; border-radius: 4px }}
        pre code, pre samp {{ background: none; padding: 0 }}
        blockquote {{ border-left: 3px solid {border}; margin: 1em 0; padding-left: 16px; color: {muted} }}
        table {{ border-collapse: collapse }}
        td, th {{ border: 1px solid {border}; padding: 6px 10px; vertical-align: top }}
        hr {{ border: none; border-top: 1px solid {border} }}
        input, select, textarea, button {{ color: {text}; background: {control}; border-color: {border} }}"
    )
}

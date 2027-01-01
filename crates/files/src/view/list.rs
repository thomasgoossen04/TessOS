//! The files, as rows with columns or as tiles with previews. Only what is on screen is built, at
//! places worked out from the number of files, so a folder with many thousands scrolls as well.

use std::path::Path;

use g1::ui::{
    Color, Cx, Element, ElementId, Point, Rect, Visual, column, div, image, label, row, scroll_y,
};
use g1::uic::{
    Size, UiIcon, UicTheme, Variant, btn, current_theme, empty_state, muted, tone_text, tr,
    ui_icon, ui_icon_styled,
};

use super::{
    Act, Files, Where,
    drag::{Drag, Packed},
    menu::Menu,
    selection,
};
use crate::entry::{self, Entry, Kind, SortBy};
use crate::sys;

pub(super) const SCROLL: &str = "files-list";
const PAD: f32 = 10.0;
const HEADING: f32 = 34.0;
pub(super) const TILE: f32 = 128.0;
pub(super) const TILE_HEIGHT: f32 = 138.0;

/// Where every file is in the list. Files found by meaning come after the others, under a heading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Layout {
    cols: usize,
    width: f32,
    height: f32,
    count: usize,
    split: Option<usize>,
}

impl Layout {
    fn new(width: f32, grid: bool, row: f32, count: usize, split: Option<usize>) -> Layout {
        let inner = (width - 2.0 * PAD).max(TILE);
        let cols = if grid {
            (inner / TILE).floor() as usize
        } else {
            1
        };
        Layout {
            cols,
            width: inner / cols as f32,
            height: if grid { TILE_HEIGHT } else { row },
            count,
            split,
        }
    }

    /// The first file, the number of files and the top of each group's heading.
    fn groups(&self) -> [(usize, usize, f32); 2] {
        let first = self.split.unwrap_or(self.count);
        let top = PAD + self.rows(first) * self.height;
        [(0, first, PAD), (first, self.count - first, top)]
    }

    fn rows(&self, count: usize) -> f32 {
        count.div_ceil(self.cols) as f32
    }

    fn rect(&self, at: usize) -> Rect {
        let [first, second] = self.groups();
        let (start, top) = if at < second.0 || self.split.is_none() {
            (first.0, first.2)
        } else {
            (second.0, second.2 + HEADING)
        };
        let at = at - start;
        Rect::new(
            PAD + (at % self.cols) as f32 * self.width,
            top + (at / self.cols) as f32 * self.height,
            self.width,
            self.height,
        )
    }

    fn total(&self) -> f32 {
        let [_, (_, count, top)] = self.groups();
        let heading = if self.split.is_some() { HEADING } else { 0.0 };
        top + heading + self.rows(count) * self.height + PAD
    }

    /// The files between two heights.
    fn between(&self, top: f32, bottom: f32) -> Vec<usize> {
        let mut seen = Vec::new();
        for (start, count, head) in self.groups() {
            let head = if start > 0 || self.split == Some(0) && count == self.count {
                head + HEADING
            } else {
                head
            };
            let row = |y: f32| ((y - head) / self.height).floor().max(0.0) as usize;
            if bottom < head {
                continue;
            }
            let from = (row(top) * self.cols).min(count);
            let to = ((row(bottom) + 1) * self.cols).min(count);
            seen.extend(start + from..start + to);
        }
        seen
    }
}

pub(super) fn item_id(entry: &Entry) -> ElementId {
    ElementId::new(&format!("file:{}", entry.path.display()))
}

pub(super) fn tint(t: &UicTheme, kind: Kind) -> Color {
    let p = &t.palette;
    match kind {
        Kind::Folder => p.accent,
        Kind::Image | Kind::Video | Kind::Audio => tone_text(t, g1::uic::Tone::Success),
        Kind::Archive | Kind::Program => tone_text(t, g1::uic::Tone::Warning),
        _ => p.muted,
    }
}

impl Files {
    fn layout(&self, n: usize, cx: Option<&Cx>) -> Layout {
        let t = current_theme();
        let tab = &self.tabs[n];
        // Before the first frame has measured the list, a guess does.
        let width = cx
            .and_then(|cx| cx.rect_of(SCROLL))
            .map_or(self.width.get(), |r| r.width);
        self.width.set(width);
        let row = if tab.finding() || tab.at == Where::Trash {
            t.dense(44.0)
        } else {
            t.dense(32.0)
        };
        Layout::new(width, self.settings.grid, row, tab.shown.len(), tab.split)
    }

    /// Scrolls the least that brings the file on screen, in the next frame.
    pub(super) fn reveal(&mut self, n: usize, at: usize) {
        self.show = Some((self.tabs[n].id, at));
    }

    /// Moves the cursor with the arrows and their like.
    pub(super) fn steer(&mut self, key: g1::ui::Key, extend: bool, ctrl: bool, cx: &Cx) {
        use g1::ui::Key;
        if self.desk.is_some() {
            return self.steer_desk(key, extend, cx);
        }
        let layout = self.layout(self.tab, Some(cx));
        let last = match self.here().shown.len() {
            0 => return,
            n => n - 1,
        };
        let page = cx
            .rect_of(SCROLL)
            .map_or(10, |r| (r.height / layout.height) as usize)
            .max(1)
            * layout.cols;
        let grid = self.settings.grid;
        let at = self.here().cursor;
        let from = at.unwrap_or(0);
        let to = match key {
            Key::Home => 0,
            Key::End => last,
            Key::Up | Key::Down | Key::PageUp | Key::PageDown if at.is_none() => 0,
            Key::Up => from.saturating_sub(layout.cols),
            Key::Down => (from + layout.cols).min(last),
            Key::PageUp => from.saturating_sub(page),
            Key::PageDown => (from + page).min(last),
            Key::Left if grid => from.saturating_sub(1),
            Key::Right if grid => (from + 1).min(last),
            _ => return,
        };
        if !ctrl {
            self.point_at(to, extend);
        }
    }

    pub(super) fn list_part(&mut self, cx: &mut Cx) -> Element {
        let mut part = column().grow(1.0).min_width(0.0).full_height();
        if !self.settings.grid {
            part = part.child(self.columns(cx));
        }
        let tab = self.here();
        let nothing = if !tab.problem.is_empty() {
            let title = match tab.at {
                Where::Archive(..) => tr!("This archive can't be shown"),
                _ => tr!("This folder can't be shown"),
            };
            Some((title, tab.problem.clone()))
        } else if !tab.shown.is_empty() || tab.loading {
            None
        } else if tab.finding() {
            (!tab.searching && tab.note.is_empty()).then(|| {
                (
                    tr!("Nothing found"),
                    tr!("Try fewer words, or search everywhere."),
                )
            })
        } else if tab.at == Where::Trash {
            Some((
                tr!("The trash is empty"),
                tr!("What you throw away waits here."),
            ))
        } else if matches!(tab.at, Where::Archive(..)) && tab.entries.is_empty() {
            Some((tr!("This folder is empty"), String::new()))
        } else if !tab.entries.is_empty() && self.picker.is_none() {
            Some((tr!("Only hidden files"), tr!("Press Ctrl+H to show them.")))
        } else if self.picker.is_some() {
            Some((tr!("Nothing to choose here"), tr!("Open another folder.")))
        } else {
            Some((
                tr!("This folder is empty"),
                tr!("Drop or paste files here."),
            ))
        };
        let layout = self.layout(self.tab, Some(cx));
        let view = cx
            .rect_of(SCROLL)
            .unwrap_or(Rect::new(0.0, 0.0, 800.0, 900.0));
        if let Some(scroll) = self.here_mut().scroll.take() {
            cx.set_scroll_offset(SCROLL, scroll);
        }
        let mut top = cx.scroll_offset(SCROLL);
        if let Some((tab, at)) = self.show
            && tab == self.here().id
            && at < self.here().shown.len()
        {
            self.show = None;
            let rect = layout.rect(at);
            let wanted = top
                .min(rect.y - PAD)
                .max(rect.bottom() + PAD - view.height)
                .max(0.0);
            if wanted != top {
                top = wanted;
                cx.set_scroll_offset(SCROLL, top);
                cx.request_redraw();
            }
        }

        let area = scroll_y(SCROLL)
            .grow(1.0)
            .min_height(0.0)
            .full_width()
            .takes_text();
        if let Some((title, text)) = nothing {
            let refresh = self.here().problem.is_empty();
            let again = (!refresh).then(|| {
                let again = btn(&tr!("Try again"), Variant::Outline, Size::Sm).id("files-again");
                if again.clicked() {
                    self.acts.push(Act::Refresh);
                }
                again
            });
            self.empty_clicks(&area, view, top, cx);
            return part.child(
                area.child(
                    column()
                        .padding(48.0)
                        .child(empty_state(&title, &text, again)),
                ),
            );
        }

        self.scroll_held(cx, view, layout.total());
        let mut rows = div().height(layout.total()).full_width().shrink(0.0);
        let mut touched = false;
        // Nothing can be put into an archive.
        let packed = self.in_archive().is_some();
        for at in layout.between(top - layout.height, top + view.height + layout.height) {
            let entry = self.here().shown[at].clone();
            let rect = layout.rect(at);
            let id = item_id(&entry);
            let dropping = entry.dir
                && !packed
                && self.over_list(view, cx)
                && self.drop_here(cx, id, &entry.path);
            let item = if self.settings.grid {
                self.tile(&entry, at, dropping)
            } else {
                self.line(&entry, at, dropping, layout.width)
            };
            let item = item
                .absolute(rect.x, rect.y)
                .size(rect.width, rect.height)
                .id(id)
                .interactive();
            touched |= cx.just_pressed() == id;
            self.item_clicks(&item, &entry, at, cx);
            rows = rows.child(item);
        }
        if let Some(split) = self.here().split {
            let [_, (_, _, y)] = layout.groups();
            let count = self.here().shown.len() - split;
            rows = rows.child(
                row()
                    .absolute(PAD + 8.0, y)
                    .height(HEADING)
                    .gap(8.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Lightbulb, 14.0))
                    .child(label(tr!("Related by meaning")).text_size(12.0).medium())
                    .child(muted(&count.to_string()).text_size(12.0)),
            );
        }
        let under = |area: Rect| {
            let mut near = layout.between(area.y, area.bottom());
            near.retain(|at| !layout.rect(*at).intersect(area).is_empty());
            near
        };
        if let Some(band) = self.band(under, view, top, cx) {
            rows = rows.child(band);
        }
        if !touched {
            self.empty_clicks(&area, view, top, cx);
        }
        part.child(area.child(rows))
    }

    fn over_list(&self, view: Rect, cx: &Cx) -> bool {
        view.contains(cx.mouse_position())
    }

    /// Clicks beside the files: they clear the selection, open the folder's menu and start a
    /// rectangle that selects.
    pub(super) fn empty_clicks(&mut self, area: &Element, view: Rect, top: f32, cx: &Cx) {
        if area.right_clicked() {
            self.here_mut().selected.clear();
            self.acts.push(Act::Menu(Menu::Folder));
        }
        // The scroll bar is at the right edge.
        let at = cx.mouse_position();
        if cx.just_pressed() == ElementId::new(SCROLL) && at.x < view.right() - 14.0 {
            self.band = Some(Point::new(at.x - view.x, at.y - view.y + top));
            if !cx.modifiers().ctrl {
                let tab = self.here_mut();
                tab.selected.clear();
                tab.cursor = None;
                tab.anchor = None;
            }
        }
    }

    /// The rectangle being drawn, which selects the files `under` it.
    pub(super) fn band(
        &mut self,
        under: impl Fn(Rect) -> Vec<usize>,
        view: Rect,
        top: f32,
        cx: &Cx,
    ) -> Option<Element> {
        let from = self.band?;
        if !cx.mouse_down() {
            self.band = None;
            return None;
        }
        let mouse = cx.mouse_position();
        let to = Point::new(mouse.x - view.x, mouse.y - view.y + top);
        let area = Rect::new(
            from.x.min(to.x),
            from.y.min(to.y),
            (from.x - to.x).abs(),
            (from.y - to.y).abs(),
        );
        if area.width < 4.0 && area.height < 4.0 {
            return None;
        }
        let touched = under(area);
        let keep = cx.modifiers().ctrl;
        let tab = self.here_mut();
        if !keep {
            tab.selected.clear();
        }
        for at in touched {
            tab.selected.insert(tab.shown[at].path.clone());
        }
        let accent = current_theme().palette.accent;
        Some(
            div()
                .absolute(area.x, area.y)
                .size(area.width, area.height)
                .background(accent.with_alpha(0.14))
                .border(1.0, accent.with_alpha(0.6)),
        )
    }

    pub(super) fn item_clicks(&mut self, item: &Element, entry: &Entry, at: usize, cx: &Cx) {
        let keys = cx.modifiers();
        let picked = self.here().selected.contains(&entry.path);
        if cx.just_pressed() == item.element_id() {
            cx_grab(self, entry, picked, cx);
        }
        if item.right_clicked() {
            if !picked {
                self.point_at(at, false);
            }
            self.acts.push(Act::Menu(Menu::Files));
        }
        if !item.clicked() {
            return;
        }
        let now = cx.time();
        let twice = self
            .last_click
            .take()
            .is_some_and(|(path, then)| path == entry.path && now - then < 0.4);
        if twice && !keys.ctrl && !keys.shift {
            self.point_at(at, false);
            self.acts.push(Act::Open(vec![entry.path.clone()]));
            return;
        }
        self.last_click = Some((entry.path.clone(), now));
        let single = self.picker.as_ref().is_some_and(|p| !p.request.multiple);
        if keys.ctrl && !single {
            let tab = self.here_mut();
            if !tab.selected.remove(&entry.path) {
                tab.selected.insert(entry.path.clone());
            }
            tab.cursor = Some(at);
            tab.anchor = Some(at);
        } else {
            self.point_at(at, keys.shift && !single);
        }
        if let Some(picker) = &mut self.picker
            && picker.request.pick == crate::pick::Pick::Save
            && !entry.dir
        {
            picker.name.set_text(entry.name.clone());
        }
    }

    /// The headings of the columns, which sort by them.
    fn columns(&mut self, cx: &Cx) -> Element {
        let t = current_theme();
        let width = cx.rect_of(SCROLL).map_or(800.0, |r| r.width);
        let settings = self.settings;
        let mut heads = row()
            .height(t.dense(30.0))
            .padding_xy(PAD + 8.0, 0.0)
            .gap(12.0)
            .align_center()
            .shrink(0.0);
        for by in [SortBy::Name, SortBy::Size, SortBy::Kind, SortBy::Modified] {
            let Some(size) = column_width(by, width) else {
                continue;
            };
            let on = settings.sort == by && !(self.here().finding());
            let mut head = row()
                .id(ElementId::new(&format!("files-by-{}", by.label())))
                .gap(4.0)
                .align_center()
                .interactive()
                .child(label(by.title()).text_size(12.0).text_color(if on {
                    t.palette.text
                } else {
                    t.palette.muted
                }));
            if on {
                let arrow = if settings.descending {
                    UiIcon::ChevronDown
                } else {
                    UiIcon::ChevronUp
                };
                head = head.child(ui_icon(arrow, 12.0));
            }
            if head.clicked() {
                self.acts.push(Act::Sort(by));
            }
            heads = heads.child(sized(head, size));
        }
        column().shrink(0.0).child(heads).child(
            div()
                .full_width()
                .height(t.style.border_width.max(1.0))
                .background(t.palette.line),
        )
    }

    fn look_of(&self, entry: &Entry, at: usize, dropping: bool) -> (Color, Color, f32) {
        let t = current_theme();
        let tab = self.here();
        let picked = tab.selected.contains(&entry.path);
        let fill = if picked || dropping {
            selection(&t)
        } else {
            Color::TRANSPARENT
        };
        let border = if dropping || tab.cursor == Some(at) && picked && tab.selected.len() > 1 {
            t.palette.accent
        } else {
            Color::TRANSPARENT
        };
        (fill, border, if entry.hidden() { 0.6 } else { 1.0 })
    }

    fn line(&mut self, entry: &Entry, at: usize, dropping: bool, width: f32) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let (fill, border, opacity) = self.look_of(entry, at, dropping);
        let small = |text: String| label(text).text_size(12.5).text_color(p.muted).truncate();
        let preview = (entry.kind == Kind::Image || entry.shortcut())
            .then(|| self.thumbs.get(entry))
            .flatten();
        let icon = match preview {
            Some(picture) => image(&picture).size(22.0, 22.0).rounded(3.0),
            None => ui_icon_styled(entry.icon(), 18.0, tint(&t, entry.kind)),
        };
        let mut name = column().grow(1.0).min_width(0.0).child(
            label(&entry.name)
                .text_size(13.5)
                .text_color(p.text)
                .truncate(),
        );
        if !entry.note.is_empty() {
            name = name.child(small(entry.note.clone()).text_size(11.5));
        }
        let name = row()
            .gap(10.0)
            .align_center()
            .child(row().width(22.0).justify_center().shrink(0.0).child(icon))
            .child(name)
            .children(
                entry
                    .link
                    .then(|| ui_icon_styled(UiIcon::Link, 12.0, p.muted)),
            );
        let mut line = row()
            .padding_xy(8.0, 0.0)
            .gap(12.0)
            .align_center()
            .rounded(t.style.radius.min(8.0))
            .background(fill)
            .border(1.0, border)
            .opacity(opacity)
            .hover(Visual::background(if fill.a > 0.0 {
                fill
            } else {
                p.field
            }))
            .child(sized(name, 0.0));
        for by in [SortBy::Size, SortBy::Kind, SortBy::Modified] {
            let Some(size) = column_width(by, width + 2.0 * PAD) else {
                continue;
            };
            let text = match by {
                SortBy::Size if entry.dir => String::new(),
                SortBy::Size => entry::size_text(entry.size),
                SortBy::Kind => entry.kind.title(),
                _ => entry::date_text(entry.modified, sys::now()),
            };
            line = line.child(sized(small(text), size));
        }
        line
    }

    pub(super) fn tile(&mut self, entry: &Entry, at: usize, dropping: bool) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let (fill, border, opacity) = self.look_of(entry, at, dropping);
        let preview = self.thumbs.get(entry);
        // A program's icon has a shape and colors of its own.
        let own = preview.is_some() && entry.shortcut();
        let picture = match preview {
            Some(picture) if own => image(&picture).size(68.0, 68.0),
            Some(picture) => image(&picture).size(80.0, 80.0).rounded(4.0),
            None => ui_icon_styled(entry.icon(), 52.0, tint(&t, entry.kind)),
        };
        // On a wallpaper of any color, only a ground of their own keeps the others and all names
        // readable.
        let ground = self.desk.is_some().then(|| p.surface.with_alpha(0.72));
        let picture = match ground {
            Some(color) if !own => row()
                .size(76.0, 76.0)
                .align_center()
                .justify_center()
                .rounded(t.style.radius.min(12.0))
                .background(color)
                .child(picture.max_width(76.0)),
            _ => picture,
        };
        let shown = match &self.desk {
            Some(desk) => entry.desk_name(desk.extensions),
            None => &entry.name,
        };
        let mut tile = column()
            .padding(6.0)
            .gap(4.0)
            .align_center()
            .rounded(t.style.radius.min(12.0))
            .background(fill)
            .border(1.0, border)
            .opacity(opacity)
            .hover(Visual::background(if fill.a > 0.0 {
                fill
            } else {
                p.field
            }))
            .child(
                row()
                    .height(84.0)
                    .align_center()
                    .justify_center()
                    .shrink(0.0)
                    .child(picture),
            );
        let mut name = column().align_center();
        for part in name_lines(shown) {
            name = name.child(
                label(part)
                    .text_size(12.5)
                    .text_color(p.text)
                    .max_width(TILE - 24.0)
                    .truncate(),
            );
        }
        if let Some(color) = ground {
            name = name.padding_xy(6.0, 1.0).rounded(6.0).background(color);
        }
        tile = tile.child(name);
        tile
    }
}

/// Holds the pressed files, in case the mouse drags them.
fn cx_grab(app: &mut Files, entry: &Entry, picked: bool, cx: &Cx) {
    if app.picker.is_some() || app.here().at == Where::Trash {
        return;
    }
    let files = if picked {
        app.here().chosen_paths()
    } else {
        vec![entry.path.clone()]
    };
    app.drag = Some(Drag {
        files,
        from: cx.mouse_position(),
        moving: false,
        out: false,
        packed: app.in_archive().is_some().then(Packed::default),
    });
}

/// The width of a column; `0.0` is the one that takes the rest, and none is left out.
fn column_width(by: SortBy, width: f32) -> Option<f32> {
    match by {
        SortBy::Name => Some(0.0),
        SortBy::Size => Some(76.0),
        SortBy::Kind => (width > 640.0).then_some(96.0),
        SortBy::Modified => (width > 440.0).then_some(124.0),
    }
}

fn sized(element: Element, width: f32) -> Element {
    let cell = row().min_width(0.0).child(element.min_width(0.0).grow(1.0));
    if width == 0.0 {
        cell.grow(1.0)
    } else {
        cell.width(width).shrink(0.0)
    }
}

/// A long name in two lines, the second with its end, where the extension and numbers are.
fn name_lines(name: &str) -> Vec<String> {
    const LINE: usize = 16;
    let letters: Vec<char> = name.chars().collect();
    if letters.len() <= LINE {
        return vec![name.into()];
    }
    let first = letters[..LINE].iter().collect();
    let rest = &letters[LINE..];
    let second = if rest.len() <= LINE {
        rest.iter().collect()
    } else {
        format!(
            "…{}",
            rest[rest.len() - LINE + 1..].iter().collect::<String>()
        )
    };
    vec![first, second]
}

/// Where a click outside of the files belongs to.
pub(super) fn parent_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_on_screen_is_built() {
        let list = Layout::new(820.0, false, 32.0, 100_000, None);
        assert_eq!(list.between(3200.0, 3500.0), (99..=109).collect::<Vec<_>>());
        assert_eq!(list.rect(100).y, PAD + 3200.0);
        assert_eq!(list.total(), 2.0 * PAD + 3_200_000.0);
    }

    #[test]
    fn files_found_by_meaning_follow_their_heading() {
        let grid = Layout::new(2.0 * PAD + 4.0 * TILE, true, 32.0, 10, Some(5));
        assert_eq!(grid.cols, 4);
        // Five tiles take two rows, and the second group starts on a row of its own.
        let first = grid.rect(5);
        assert_eq!((first.x, first.y), (PAD, PAD + 2.0 * TILE_HEIGHT + HEADING));
        assert_eq!(grid.between(0.0, grid.total()), (0..10).collect::<Vec<_>>());
        let only = Layout::new(820.0, false, 32.0, 3, Some(0));
        assert_eq!(only.rect(0).y, PAD + HEADING);
        assert_eq!(only.between(0.0, only.total()), [0, 1, 2]);
        let empty = Layout::new(820.0, true, 32.0, 0, None);
        assert!(empty.between(0.0, 500.0).is_empty());
    }

    #[test]
    fn long_names_keep_their_end() {
        assert_eq!(name_lines("short.txt"), ["short.txt"]);
        let long = name_lines("a very long name of a holiday picture (12).jpg");
        assert_eq!(long.len(), 2);
        assert!(long[1].ends_with("(12).jpg"));
    }
}

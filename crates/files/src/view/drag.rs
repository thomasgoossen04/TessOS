//! Files held by the mouse. A drag starts in this window and is then handed to the system, which
//! carries a picture of the files over every window and tells this one where they are, like files that
//! come from another program. Where the system can't, the window goes on with the mouse by itself and
//! draws the picture.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use g1::ui::{
    Cx, DragOut, DropAction, Element, ElementId, FilesDropped, Point, Rect, Shadows, Size, column,
    div, image, label, row,
};
use g1::uic::{current_theme, tr, trn, ui_icon_styled};

use super::{Act, Files, Where, folder_name, list};
use crate::entry::Entry;
use crate::ops::{Op, Progress};
use crate::paths;

/// How far the mouse moves before a press is a drag.
const START: f32 = 8.0;
/// The size of the picture of the files, and where the mouse is in it: beside the picture, so that
/// what is under the mouse stays in view.
const PICTURE: Size = Size::new(150.0, 116.0);
const HOLD: Point = Point::new(8.0, 4.0);
/// How long files are held over a tab before it opens.
const SPRING: f64 = 0.6;
/// How close to an edge of the list they scroll it, and how far in a second at most.
const EDGE: f32 = 44.0;
const SPEED: f32 = 900.0;

/// Files of this window under the mouse.
pub(super) struct Drag {
    pub(super) files: Vec<PathBuf>,
    pub(super) from: Point,
    pub(super) moving: bool,
    /// The system has the files, and the window its mouse back.
    pub(super) out: bool,
    /// For files in an archive, which are only ever copied.
    pub(super) packed: Option<Packed>,
}

/// Files that are dragged out of an archive. They are unpacked once the mouse moves, and only then
/// can the system have them.
#[derive(Default)]
pub(super) struct Packed {
    progress: Option<Arc<Progress>>,
    ready: bool,
    /// The system was asked to carry them.
    given: bool,
}

impl Drag {
    /// Whether the files are still being unpacked.
    pub(super) fn waits(&self) -> bool {
        self.packed.as_ref().is_some_and(|p| !p.ready)
    }
}

/// Where files go that were let go of before they were unpacked.
pub(super) struct Landing {
    to: PathBuf,
    progress: Option<Arc<Progress>>,
}

/// Where files are let go of.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Target {
    Folder(PathBuf),
    Trash,
}

/// The files of a `text/uri-list` that are on this computer.
fn files_of(list: &str) -> Vec<PathBuf> {
    let lines = list.lines().filter(|line| !line.starts_with('#'));
    lines.filter_map(paths::from_uri).collect()
}

/// How far to scroll in a second with files held at `y` in a list from `top` to `bottom`.
fn scrolling(y: f32, top: f32, bottom: f32) -> f32 {
    let edge = EDGE.min((bottom - top) / 4.0);
    if edge <= 0.0 || y < top || y > bottom {
        0.0
    } else if y < top + edge {
        -SPEED * (top + edge - y) / edge
    } else if y > bottom - edge {
        SPEED * (y - bottom + edge) / edge
    } else {
        0.0
    }
}

impl Files {
    /// Starts a frame: nothing is a target, and the system may have taken the files over.
    pub(super) fn follow_drag(&mut self, cx: &Cx) {
        self.drop = None;
        if let Some(drag) = self.drag.as_mut().filter(|_| cx.dragging_out()) {
            drag.out = true;
        }
    }

    /// Whether files are held over the window, its own or another's, that it could take.
    fn holding(&self, cx: &Cx) -> bool {
        self.picker.is_none()
            && self.dialog.is_none()
            && (cx.files_over().is_some() || self.drag.as_ref().is_some_and(|d| d.moving && !d.out))
    }

    /// Whether the files held are in an archive, from which they can only be copied.
    fn holds_packed(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.packed.is_some())
    }

    /// Marks the element `id` as a place to drop files on while the mouse is over it.
    pub(super) fn drop_here(&mut self, cx: &Cx, id: ElementId, dir: &Path) -> bool {
        let inside = |drag: &Drag| drag.files.iter().any(|f| dir.starts_with(f));
        if !over(cx, id) || !self.holding(cx) || self.drag.as_ref().is_some_and(inside) {
            return false;
        }
        self.drop = Some(Target::Folder(dir.to_owned()));
        true
    }

    /// The same for the trash.
    pub(super) fn trash_here(&mut self, cx: &Cx, id: ElementId) -> bool {
        let takes = over(cx, id) && self.holding(cx) && !self.holds_packed();
        if takes {
            self.drop = Some(Target::Trash);
        }
        takes
    }

    /// Opens the tab `n` once files were held over it for a moment.
    pub(super) fn spring(&mut self, cx: &mut Cx, id: ElementId, n: usize) {
        if !over(cx, id) || !self.holding(cx) {
            self.springs = self.springs.filter(|(held, _)| *held != id);
            return;
        }
        match self.springs {
            Some((held, since)) if held == id => {
                if n != self.tab && cx.time() - since > SPRING {
                    self.acts.push(Act::ShowTab(n));
                }
            }
            _ => self.springs = Some((id, cx.time())),
        }
        cx.request_redraw_after(std::time::Duration::from_millis(100));
    }

    /// Scrolls the list while files are held at its upper or lower edge.
    pub(super) fn scroll_held(&mut self, cx: &mut Cx, view: Rect, total: f32) {
        if self.desk.is_some() || !self.holding(cx) || !view.contains(cx.mouse_position()) {
            return;
        }
        let speed = scrolling(cx.mouse_position().y, view.y, view.bottom());
        let top = cx.scroll_offset(list::SCROLL);
        // A frame after a long rest would jump.
        let to = top + speed * cx.delta_time().min(0.05);
        let to = to.clamp(0.0, (total - view.height).max(0.0));
        if to != top {
            cx.set_scroll_offset(list::SCROLL, to);
            cx.request_redraw();
        }
    }

    /// The open folder takes what is let go of beside its folders, unless it comes from there.
    fn beside(&self, cx: &Cx) -> Option<Target> {
        if !over(cx, ElementId::new(list::SCROLL)) {
            return None;
        }
        let tab = self.here();
        if tab.at == Where::Trash && !self.holds_packed() {
            return Some(Target::Trash);
        }
        let folder = tab.folder()?;
        let from_here = |drag: &Drag| {
            let mut files = drag.files.iter();
            files.any(|f| folder.starts_with(f) || f.parent() == Some(folder))
        };
        let own = self.drag.as_ref().is_some_and(from_here);
        (!own).then(|| Target::Folder(folder.to_owned()))
    }

    /// Follows the files that the mouse holds until they are let go of.
    pub(super) fn drop_files(&mut self, cx: &mut Cx) {
        if self.holding(cx) && self.drop.is_none() {
            self.drop = self.beside(cx);
        }
        if let Some(files) = cx.files_dropped() {
            self.take_files(&files, cx);
            return;
        }
        if let Some(files) = cx.files_over() {
            if !self.holding(cx) {
                return;
            }
            let moves = files.can_move && !cx.modifiers().ctrl;
            // An icon of the desktop is put in another place on it.
            let placed = self.desk.is_some() && self.drag.is_some();
            match &self.drop {
                Some(Target::Folder(_)) if moves => cx.accept_files(DropAction::Move),
                Some(Target::Folder(_)) => cx.accept_files(DropAction::Copy),
                Some(Target::Trash) if files.can_move => cx.accept_files(DropAction::Move),
                None if placed => cx.accept_files(DropAction::Move),
                _ => {}
            }
            return;
        }
        let Some(drag) = &mut self.drag else { return };
        if drag.out {
            if !cx.dragging_out() {
                self.drag = None;
            }
            return;
        }
        let at = cx.mouse_position();
        let moved = (at.x - drag.from.x).hypot(at.y - drag.from.y) > START;
        let starts = moved && !drag.moving && cx.mouse_down();
        drag.moving |= starts;
        let unpacked = drag.moving && drag.packed.as_ref().is_some_and(|p| p.ready && !p.given);
        if starts && drag.waits() {
            let files = drag.files.clone();
            self.take_out(&files);
        } else if (starts || unpacked) && cx.mouse_down() {
            let can_move = drag.packed.is_none();
            if let Some(packed) = &mut drag.packed {
                packed.given = true;
            }
            let files = drag.files.clone();
            let uris = files.iter().map(|f| format!("{}\r\n", paths::uri(f)));
            cx.start_drag_out(DragOut {
                uri_list: uris.collect(),
                can_move,
                icon: Some(self.picture(&files)),
                icon_size: PICTURE,
                hotspot: HOLD,
            });
        }
        if cx.mouse_down() {
            return;
        }
        let Some(drag) = self.drag.take().filter(|d| d.moving) else {
            return;
        };
        if drag.waits() {
            let progress = drag.packed.and_then(|p| p.progress);
            match self.drop.take() {
                Some(Target::Folder(to)) => self.landing = Some(Landing { to, progress }),
                _ => stop(progress.as_ref()),
            }
            return;
        }
        let moving = drag.packed.is_none() && !cx.modifiers().ctrl;
        match self.drop.take() {
            Some(target) => self.let_go(drag.files, target, moving),
            None if self.desk.is_some() => self.drop_icons(&drag.files, drag.from, cx),
            None => {}
        }
    }

    /// Whether files of an archive are wanted that aren't unpacked.
    pub(super) fn taking(&self) -> bool {
        let landing = self.landing.as_ref();
        landing.is_some_and(|l| l.progress.is_none()) || self.drag.as_ref().is_some_and(Drag::waits)
    }

    /// Notes what unpacks the files that are dragged out.
    pub(super) fn unpacking(&mut self, progress: Arc<Progress>) {
        if let Some(landing) = self.landing.as_mut().filter(|l| l.progress.is_none()) {
            landing.progress = Some(progress);
        } else if let Some(packed) = self.drag.as_mut().and_then(|d| d.packed.as_mut()) {
            packed.progress = Some(progress);
        }
    }

    /// Goes on with files that are unpacked now, if they are still wanted.
    pub(super) fn unpacked(&mut self, files: Vec<PathBuf>, by: &Arc<Progress>) {
        let same = |p: &Option<Arc<Progress>>| p.as_ref().is_some_and(|p| Arc::ptr_eq(p, by));
        if let Some(landing) = self.landing.take_if(|l| same(&l.progress)) {
            self.transfer(files, landing.to, false);
        } else if let Some(drag) = &mut self.drag
            && let Some(packed) = drag.packed.as_mut().filter(|p| same(&p.progress))
        {
            packed.ready = true;
            drag.files = files;
        }
    }

    /// Files that the system let go of over the window.
    fn take_files(&mut self, dropped: &FilesDropped, cx: &Cx) {
        let files = files_of(&dropped.uri_list);
        let own = self.drag.take().filter(|d| d.out);
        let target = self.drop.take();
        if files.is_empty() {
            let why = tr!("Only files on this computer can be dropped here.");
            return self.fail(&tr!("Nothing was dropped"), why);
        }
        match (target, own) {
            (Some(target), _) => self.let_go(files, target, dropped.action == DropAction::Move),
            (None, Some(own)) if self.desk.is_some() => self.drop_icons(&files, own.from, cx),
            _ => {}
        }
    }

    fn let_go(&mut self, mut files: Vec<PathBuf>, target: Target, moving: bool) {
        let to = match target {
            Target::Trash => return self.run_op(Op::Trash(files)),
            Target::Folder(to) => to,
        };
        // An icon from the desktop of another monitor.
        let on_desk = self.desk.is_some() && self.here().folder() == Some(to.as_path());
        if on_desk && moving {
            return self.paste_files(files, to, true);
        }
        files.retain(|f| !to.starts_with(f) && !(moving && f.parent() == Some(to.as_path())));
        if !files.is_empty() {
            self.transfer(files, to, moving);
        }
    }

    /// What the mouse carries: the first of the files, how many there are, and their name.
    fn picture(&mut self, files: &[PathBuf]) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let shown = &self.here().shown;
        let first = files.first().and_then(|file| {
            let found = shown.iter().find(|e| e.path == *file).cloned();
            found.or_else(|| Entry::read(file).ok())
        });
        let Some(first) = first else { return div() };
        let inside = match self.thumbs.get(&first) {
            Some(preview) => image(&preview).size(56.0, 56.0).rounded(4.0),
            None => ui_icon_styled(first.icon(), 38.0, list::tint(&t, first.kind)),
        };
        let radius = t.style.radius.min(12.0);
        let sheet = |x: f32, y: f32| {
            row()
                .absolute(x, y)
                .size(68.0, 68.0)
                .rounded(radius)
                .background(p.surface.with_alpha(1.0))
                .border(1.0, p.line)
        };
        let mut all = div().size(PICTURE.width, PICTURE.height);
        for back in (1..files.len().min(3)).rev() {
            let by = back as f32 * 5.0;
            all = all.child(sheet(22.0 + by, 10.0 + by));
        }
        all = all.child(
            sheet(22.0, 10.0)
                .align_center()
                .justify_center()
                .child(inside),
        );
        if files.len() > 1 {
            all = all.child(
                row()
                    .absolute(80.0, 2.0)
                    .height(22.0)
                    .min_width(22.0)
                    .padding_xy(6.0, 0.0)
                    .align_center()
                    .justify_center()
                    .rounded(11.0)
                    .background(p.accent)
                    .child(
                        label(files.len().to_string())
                            .text_size(12.0)
                            .medium()
                            .text_color(p.on_accent),
                    ),
            );
        }
        let name = match files.len() {
            1 => first.name.clone(),
            n => trn!(n as u64, "{n} item", "{n} items"),
        };
        all.child(
            row()
                .absolute(22.0, 92.0)
                .max_width(PICTURE.width - 24.0)
                .padding_xy(7.0, 2.0)
                .rounded(radius.min(6.0))
                .background(p.surface.with_alpha(1.0))
                .border(1.0, p.line)
                .child(
                    label(name)
                        .text_size(12.0)
                        .text_color(p.text)
                        .truncate()
                        .min_width(0.0),
                ),
        )
    }

    /// The picture where the system doesn't draw it, and what letting go here does.
    pub(super) fn held_layer(&mut self, cx: &Cx) -> Option<Element> {
        if !self.holding(cx) {
            return None;
        }
        let t = current_theme();
        let at = cx.mouse_position();
        let mut layer = div().absolute(0.0, 0.0).full_size();
        if let Some(list) = cx.rect_of(list::SCROLL).filter(|_| self.desk.is_none())
            && self.drop.is_some()
            && self.drop == self.beside(cx)
        {
            layer = layer.child(
                div()
                    .absolute(list.x + 2.0, list.y + 2.0)
                    .size(list.width - 4.0, list.height - 4.0)
                    .rounded(t.style.radius)
                    .border(2.0, t.palette.accent),
            );
        }
        let own = self.drag.as_ref().filter(|d| !d.out);
        if let Some(files) = own.map(|d| d.files.clone()) {
            let picture = self.picture(&files);
            layer = layer.child(picture.absolute(at.x - HOLD.x, at.y - HOLD.y));
        }
        let moves = !self.holds_packed()
            && cx.files_over().is_none_or(|f| f.can_move)
            && !cx.modifiers().ctrl;
        let what = match self.drop.as_ref()? {
            Target::Trash => tr!("Move to the trash"),
            Target::Folder(to) if moves => tr!("Move to {folder}", folder = folder_name(to)),
            Target::Folder(to) => tr!("Copy to {folder}", folder = folder_name(to)),
        };
        // Under the picture, or above the mouse where there is no room.
        let below = at.y + PICTURE.height + 4.0;
        let y = if below + 30.0 > cx.viewport().height {
            at.y - 34.0
        } else {
            below
        };
        let says = row()
            .padding_xy(10.0, 5.0)
            .rounded(t.style.radius.min(8.0))
            .background(t.palette.accent)
            .shadows(Shadows::default())
            .child(
                label(what)
                    .text_size(12.0)
                    .text_color(t.palette.on_accent)
                    .nowrap(),
            );
        let x = (at.x + 14.0).min(cx.viewport().width - 180.0).max(0.0);
        Some(layer.child(column().absolute(x, y).child(says)))
    }

    /// Lets go of what the window itself carries, without dropping it.
    pub(super) fn cancel_drag(&mut self) -> bool {
        let drag = self.drag.take_if(|d| !d.out);
        if let Some(packed) = drag.as_ref().and_then(|d| d.packed.as_ref()) {
            stop(packed.progress.as_ref().filter(|_| !packed.ready));
        }
        drag.is_some()
    }
}

fn stop(progress: Option<&Arc<Progress>>) {
    if let Some(progress) = progress {
        progress.stop.store(true, Ordering::Relaxed);
    }
}

fn over(cx: &Cx, id: ElementId) -> bool {
    let at = cx.mouse_position();
    cx.rect_of(id).is_some_and(|r| r.contains(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_this_computer_are_taken() {
        let list = "# from a browser\r\nfile:///a%20b.txt\r\nhttps://tess.os/c\r\nfile:///d\r\n";
        assert_eq!(files_of(list), [Path::new("/a b.txt"), Path::new("/d")]);
    }

    #[test]
    fn files_scroll_the_list_only_at_its_edges() {
        assert_eq!(scrolling(300.0, 100.0, 500.0), 0.0);
        assert!(scrolling(110.0, 100.0, 500.0) < scrolling(130.0, 100.0, 500.0));
        assert_eq!(scrolling(500.0, 100.0, 500.0), SPEED);
        assert_eq!(scrolling(600.0, 100.0, 500.0), 0.0);
    }
}

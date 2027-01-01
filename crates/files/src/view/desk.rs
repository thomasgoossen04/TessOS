//! The icons on the desktop: the files of one folder over a monitor, each where the owner put it.
//! With one surface per monitor, each icon belongs to one monitor (defaulting to the primary) and
//! changes are merged into the shared state file under a lock. Selecting, menus, dialogs and
//! dragging are the window's own.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use g1::ui::{Cx, Element, Key, Monitor, Monitors, Point, Rect, Size, div, scroll_y};
use g1::uic::ornate;

use super::list::{SCROLL, TILE, TILE_HEIGHT, item_id};
use super::{Act, Files, Where};
use crate::paths;

const MARGIN: f32 = 12.0;
/// Places of files that are gone are kept up to this many, for when a file comes back.
const KEPT: usize = 500;

/// A place on a monitor: the column from the left and the row from the top.
type Spot = (u32, u32);

/// Where an icon sits: its monitor (none for a single surface) and cell (none until settled).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Placed {
    monitor: Option<String>,
    spot: Option<Spot>,
}

/// One update to merge into the shared `desktop-icons` file.
enum Change {
    /// Applies unconditionally (drag, rename, claim, arrange, move to monitor).
    Set(String, Placed),
    /// Applies only while the entry is missing on disk, or assigned to this monitor without a cell.
    Settle(String, Placed),
}

/// Orders connected monitors with the primary first: the one at (0, 0), or closest to it.
pub(super) fn order_monitors(list: &[Monitor]) -> Vec<String> {
    let mut ordered: Vec<&Monitor> = list.iter().collect();
    ordered.sort_by_key(|m| {
        (
            i64::from(m.position.0).abs() + i64::from(m.position.1).abs(),
            m.position.0,
            m.position.1,
            m.name.as_str(),
        )
    });
    ordered.into_iter().map(|m| m.name.clone()).collect()
}

/// Whether `shell.conf` restricts this desktop section to one named monitor.
pub(super) fn single_monitor(text: &str, section: &str) -> bool {
    tess_bar::shell_section(text, section)
        .and_then(|keys| keys.get("monitor").copied())
        .is_some_and(|m| m != "all" && m != "any")
}

/// Reads whether this desktop section is pinned to a single monitor in `shell.conf`.
pub(super) fn is_solo(section: Option<&str>) -> bool {
    let Some(section) = section else {
        return false;
    };
    let path = paths::config().join("tessos/shell.conf");
    std::fs::read_to_string(path).is_ok_and(|text| single_monitor(&text, section))
}

/// Where the owner put the icons.
#[derive(Default)]
pub(crate) struct Desk {
    pub(super) spots: HashMap<String, Placed>,
    /// Where they are kept; tests keep them nowhere.
    pub(super) file: Option<PathBuf>,
    /// The monitor this surface covers, or none when there is only one surface.
    pub(super) monitor: Option<String>,
    /// Connected monitors, with the primary first.
    monitors: Vec<String>,
    /// True when `shell.conf` pins this desktop section to one named monitor.
    solo: bool,
    /// Names are shown with their extension.
    pub(super) extensions: bool,
}

impl Desk {
    pub(crate) fn load() -> Desk {
        let file = paths::state().join("tessos/desktop-icons");
        let monitor = tess_shell::monitor();
        let monitors = monitor
            .as_ref()
            .and_then(|_| Monitors::open().ok())
            .map(|m| order_monitors(m.list()))
            .unwrap_or_default();
        let solo = is_solo(tess_shell::section().as_deref());
        Desk {
            file: Some(file.clone()),
            monitor,
            monitors,
            solo,
            extensions: tess_shell::option("extensions").is_some_and(|on| on == "true"),
            ..Desk::parse(&std::fs::read_to_string(file).unwrap_or_default())
        }
    }

    #[cfg(test)]
    pub(super) fn for_monitor(monitor: &str, monitors: &[&str], text: &str) -> Desk {
        Desk {
            monitor: Some(monitor.into()),
            monitors: monitors.iter().map(|m| (*m).into()).collect(),
            ..Desk::parse(text)
        }
    }

    /// Lines of `<column> <row> <name>`, `@<monitor> <column> <row> <name>` or
    /// `@<monitor> - <name>`.
    pub(super) fn parse(text: &str) -> Desk {
        let spots = text.lines().filter_map(|line| {
            if let Some(rest) = line.strip_prefix('@') {
                let (monitor, rest) = rest.split_once(' ')?;
                if monitor.is_empty() {
                    return None;
                }
                let (spot, name) = if let Some(name) = rest.strip_prefix("- ") {
                    (None, name)
                } else {
                    let mut parts = rest.splitn(3, ' ');
                    let spot = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
                    (Some(spot), parts.next()?)
                };
                return Some((
                    name.to_owned(),
                    Placed {
                        monitor: Some(monitor.to_owned()),
                        spot,
                    },
                ));
            }
            let mut parts = line.splitn(3, ' ');
            let spot = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            Some((
                parts.next()?.to_owned(),
                Placed {
                    monitor: None,
                    spot: Some(spot),
                },
            ))
        });
        Desk {
            spots: spots.collect(),
            ..Desk::default()
        }
    }

    fn text(&self) -> String {
        let mut lines: Vec<String> = self
            .spots
            .iter()
            // A line break in a name would make a line of its own.
            .filter(|(name, _)| !name.contains('\n'))
            .filter_map(|(name, placed)| match (&placed.monitor, placed.spot) {
                (Some(monitor), Some((x, y)))
                    if !monitor.is_empty() && !monitor.contains(char::is_whitespace) =>
                {
                    Some(format!("@{monitor} {x} {y} {name}\n"))
                }
                (Some(monitor), None)
                    if !monitor.is_empty() && !monitor.contains(char::is_whitespace) =>
                {
                    Some(format!("@{monitor} - {name}\n"))
                }
                (None, Some((x, y))) => Some(format!("{x} {y} {name}\n")),
                _ => None,
            })
            .collect();
        lines.sort();
        lines.concat()
    }

    fn primary(&self) -> Option<&str> {
        self.monitors
            .first()
            .map(String::as_str)
            .or(self.monitor.as_deref())
    }

    /// Whether this surface shows `name`.
    pub(super) fn owns(&self, name: &str) -> bool {
        self.monitor
            .as_deref()
            .is_none_or(|me| self.owns_on(me, name))
    }

    /// Whether the surface of the monitor `me` shows `name`.
    pub(super) fn owns_on(&self, me: &str, name: &str) -> bool {
        if self.solo {
            return true;
        }
        match self.spots.get(name).and_then(|p| p.monitor.as_deref()) {
            Some(owner) if owner == me => true,
            Some(owner) if self.monitors.iter().any(|m| m == owner) => false,
            _ => self.primary() == Some(me),
        }
    }

    /// Whether `name` has its own saved place on the monitor `me` (not visiting from an unplugged
    /// one).
    fn is_native(&self, me: Option<&str>, name: &str) -> bool {
        let Some(me) = me else {
            return true;
        };
        match self.spots.get(name).and_then(|p| p.monitor.as_deref()) {
            Some(owner) => owner == me,
            None => self.solo || self.primary() == Some(me),
        }
    }

    /// Whether the icons of `monitor` are others than this one's.
    pub(super) fn shares(&self, monitor: &str) -> bool {
        !self.solo && self.monitors.iter().any(|m| m == monitor)
    }

    /// Which of `names`, the icons of `monitor`, whose surface is this large, are under `area` of it.
    pub(super) fn under_on(
        &self,
        monitor: &str,
        names: &[&str],
        width: f32,
        height: f32,
        area: Rect,
    ) -> Vec<usize> {
        let size = Size::new(width, height);
        touched(&self.places_on(Some(monitor), names, cells(size)), area)
    }

    /// Other connected monitors icons can be moved to.
    pub(super) fn other_monitors(&self) -> Vec<String> {
        if self.solo {
            return Vec::new();
        }
        let Some(me) = self.monitor.as_deref() else {
            return Vec::new();
        };
        self.monitors
            .iter()
            .filter(|m| m.as_str() != me)
            .cloned()
            .collect()
    }

    /// A place for each of `names`. One without a place of its own, or whose place is taken or off
    /// this monitor, gets the first free one, down and then to the right. What doesn't fit at all
    /// lies on the last place.
    fn places(&self, names: &[&str], cells: Spot) -> Vec<Spot> {
        self.places_on(self.monitor.as_deref(), names, cells)
    }

    fn places_on(&self, me: Option<&str>, names: &[&str], (cols, rows): Spot) -> Vec<Spot> {
        let mut taken = HashSet::new();
        let mut places: Vec<Option<Spot>> = names
            .iter()
            .map(|name| {
                if !self.is_native(me, name) {
                    return None;
                }
                let spot = self.spots.get(*name)?.spot?;
                (spot.0 < cols && spot.1 < rows && taken.insert(spot)).then_some(spot)
            })
            .collect();
        let mut free = (0..cols).flat_map(|x| (0..rows).map(move |y| (x, y)));
        for place in places.iter_mut().filter(|p| p.is_none()) {
            *place = free.by_ref().find(|spot| taken.insert(*spot));
        }
        let last = (cols - 1, rows - 1);
        places.into_iter().map(|p| p.unwrap_or(last)).collect()
    }

    /// Remembers where files that have no place yet are shown, so new ones don't push them on.
    /// Visiting icons from an unplugged monitor keep their saved place for when it comes back.
    fn settle(&mut self, names: &[&str], places: &[Spot], all_names: &[&str]) -> Vec<Change> {
        let mut changes = Vec::new();
        for (name, place) in names.iter().zip(places) {
            let needs = match self.spots.get(*name) {
                None => true,
                Some(placed) => placed.monitor == self.monitor && placed.spot.is_none(),
            };
            if needs {
                let placed = Placed {
                    monitor: self.monitor.clone(),
                    spot: Some(*place),
                };
                self.spots.insert((*name).to_owned(), placed.clone());
                changes.push(Change::Settle((*name).to_owned(), placed));
            }
        }
        if self.spots.len() > KEPT.max(all_names.len()) {
            let here: HashSet<&str> = all_names.iter().copied().collect();
            self.spots.retain(|name, _| here.contains(name.as_str()));
        }
        changes
    }

    /// Moves the files at `moved` by some columns and rows, to the nearest free places.
    fn shift(
        &mut self,
        names: &[&str],
        places: &[Spot],
        moved: &[usize],
        by: (i32, i32),
        (cols, rows): Spot,
    ) -> Vec<Change> {
        let mut taken: HashSet<Spot> = (0..names.len())
            .filter(|at| !moved.contains(at))
            .map(|at| places[at])
            .collect();
        let mut changes = Vec::new();
        for &at in moved {
            let to = |from: u32, by: i32, count: u32| {
                from.saturating_add_signed(by).min(count.saturating_sub(1))
            };
            let wanted = (to(places[at].0, by.0, cols), to(places[at].1, by.1, rows));
            let far = |(x, y): Spot| x.abs_diff(wanted.0).pow(2) + y.abs_diff(wanted.1).pow(2);
            let nearest = (0..cols)
                .flat_map(|x| (0..rows).map(move |y| (x, y)))
                .filter(|spot| !taken.contains(spot))
                .min_by_key(|spot| far(*spot))
                .unwrap_or(wanted);
            taken.insert(nearest);
            let placed = Placed {
                monitor: self.monitor.clone(),
                spot: Some(nearest),
            };
            self.spots.insert(names[at].to_owned(), placed.clone());
            changes.push(Change::Set(names[at].to_owned(), placed));
        }
        changes
    }
}

/// Applies `changes` to the shared state file under an exclusive lock so concurrent desktop
/// processes keep each other's icon positions.
fn save_changes(file: &Path, changes: Vec<Change>, keep: Option<HashSet<String>>) {
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _lock = g1::fs::FileLock::exclusive(file.with_added_extension("lock")).ok();
    let mut disk = Desk::parse(&std::fs::read_to_string(file).unwrap_or_default());
    let mut dirty = false;
    for change in changes {
        match change {
            Change::Set(name, placed) => {
                if disk.spots.get(&name) != Some(&placed) {
                    disk.spots.insert(name, placed);
                    dirty = true;
                }
            }
            Change::Settle(name, placed) => {
                let ok = match disk.spots.get(&name) {
                    None => true,
                    Some(existing) => existing.monitor == placed.monitor && existing.spot.is_none(),
                };
                if ok {
                    disk.spots.insert(name, placed);
                    dirty = true;
                }
            }
        }
    }
    if let Some(here) = keep
        && disk.spots.len() > KEPT.max(here.len())
    {
        let before = disk.spots.len();
        disk.spots.retain(|name, _| here.contains(name));
        dirty |= disk.spots.len() != before;
    }
    if dirty {
        let _ = g1::fs::write_atomic(file, disk.text().as_bytes());
    }
}

/// The columns and rows of a monitor this large.
fn cells(size: Size) -> Spot {
    let count = |length: f32, side: f32| ((length - 2.0 * MARGIN) / side).floor().max(1.0) as u32;
    (count(size.width, TILE), count(size.height, TILE_HEIGHT))
}

fn rect(spot: Spot) -> Rect {
    Rect::new(
        MARGIN + spot.0 as f32 * TILE,
        MARGIN + spot.1 as f32 * TILE_HEIGHT,
        TILE,
        TILE_HEIGHT,
    )
}

/// The places under `area`.
fn touched(places: &[Spot], area: Rect) -> Vec<usize> {
    let all = places.iter().enumerate();
    all.filter(|(_, spot)| !rect(**spot).intersect(area).is_empty())
        .map(|(at, _)| at)
        .collect()
}

/// The place next to `from` in the direction of an arrow, looking straight ahead first.
fn beside(places: &[Spot], from: usize, key: Key) -> Option<usize> {
    let (x, y) = places[from];
    let away = |&(at, spot): &(usize, &Spot)| {
        let (dx, dy) = (
            i64::from(spot.0) - i64::from(x),
            i64::from(spot.1) - i64::from(y),
        );
        let (ahead, aside) = match key {
            Key::Up => (-dy, dx.abs()),
            Key::Down => (dy, dx.abs()),
            Key::Left => (-dx, dy.abs()),
            Key::Right => (dx, dy.abs()),
            _ => return None,
        };
        (ahead > 0 && at != from).then_some(ahead + aside * 3)
    };
    places
        .iter()
        .enumerate()
        .filter_map(|item| away(&item).map(|far| (far, item.0)))
        .min()
        .map(|(_, at)| at)
}

impl Files {
    /// What `act` is on the desktop, where there are no tabs and folders open in windows.
    pub(super) fn desk_act(act: Act) -> Option<Act> {
        match act {
            Act::Tab(path) | Act::Go(Where::Folder(path)) => Some(Act::Window(path)),
            Act::Go(Where::Trash)
            | Act::Back
            | Act::Forward
            | Act::Up
            | Act::ShowTab(_)
            | Act::CloseTab(_)
            | Act::Hidden
            | Act::Grid(_)
            | Act::Sort(_)
            | Act::Preview
            | Act::Sidebar
            | Act::Find
            | Act::EditPath
            | Act::Accept
            | Act::Cancel => None,
            act => Some(act),
        }
    }

    pub(super) fn other_desk_monitors(&self) -> Vec<String> {
        self.desk
            .as_ref()
            .map(Desk::other_monitors)
            .unwrap_or_default()
    }

    /// Replaces the saved icon places after another desktop process wrote the file.
    pub(super) fn reload_desk(&mut self, spots: HashMap<String, Placed>) {
        if let Some(desk) = &mut self.desk
            && desk.spots != spots
        {
            desk.spots = spots;
            self.arrange(self.tab);
        }
    }

    /// Updates the connected monitors (primary first) after a hotplug or rearrangement.
    pub(super) fn set_desk_monitors(&mut self, monitors: Vec<String>) {
        if let Some(desk) = &mut self.desk
            && desk.monitors != monitors
        {
            desk.monitors = monitors;
            // A box over a monitor that is gone ends, with what it selected.
            if self.band.take().is_some() {
                self.here_mut().selected.clear();
                self.across.band = None;
                self.across.changed = true;
            }
            self.arrange(self.tab);
        }
    }

    /// Updates whether `shell.conf` pins this desktop section to one named monitor.
    pub(super) fn set_desk_solo(&mut self, solo: bool) {
        if let Some(desk) = &mut self.desk
            && desk.solo != solo
        {
            desk.solo = solo;
            self.arrange(self.tab);
        }
    }

    fn desk_places(&self, size: Size) -> Vec<Spot> {
        let names: Vec<&str> = self.here().shown.iter().map(|e| e.name.as_str()).collect();
        self.desk
            .as_ref()
            .map(|desk| desk.places(&names, cells(size)))
            .unwrap_or_default()
    }

    /// Changes icon places and merges the delta into the shared state file.
    fn change_desk(
        &mut self,
        prune: bool,
        change: impl FnOnce(&mut Desk, &[&str], &[&str]) -> Vec<Change>,
    ) {
        let shown = std::mem::take(&mut self.here_mut().shown);
        let entries = std::mem::take(&mut self.here_mut().entries);
        let names: Vec<&str> = shown.iter().map(|e| e.name.as_str()).collect();
        let all: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        if let Some(desk) = &mut self.desk {
            let changes = change(desk, &names, &all);
            if !changes.is_empty()
                && let Some(file) = desk.file.clone()
            {
                let keep = prune.then(|| all.iter().map(|n| (*n).to_owned()).collect());
                // A test removes its folder at the end, which a thread would make again.
                if cfg!(test) {
                    save_changes(&file, changes, keep);
                } else {
                    self.work.run(move |_| save_changes(&file, changes, keep));
                }
            }
        }
        self.here_mut().shown = shown;
        self.here_mut().entries = entries;
    }

    /// Puts this monitor's icons in the order of their names without moving other monitors' icons.
    pub(super) fn arrange_desk(&mut self) {
        self.change_desk(false, |desk, names, _| {
            let mut changes = Vec::new();
            for &name in names {
                let placed = Placed {
                    monitor: desk.monitor.clone(),
                    spot: None,
                };
                desk.spots.insert(name.to_owned(), placed.clone());
                changes.push(Change::Set(name.to_owned(), placed));
            }
            changes
        });
    }

    /// Assigns newly created or cut-pasted files in `~/Desktop` to this monitor unless they
    /// already have a spot here.
    pub(super) fn claim_desk(&mut self, files: &[PathBuf]) {
        let names: Vec<String> = files
            .iter()
            .filter_map(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .collect();
        if names.is_empty() {
            return;
        }
        let mut changed = false;
        self.change_desk(false, |desk, _, _| {
            let mut changes = Vec::new();
            for name in &names {
                let already_here = desk
                    .spots
                    .get(name)
                    .is_some_and(|p| p.monitor == desk.monitor && p.spot.is_some());
                if !already_here {
                    let placed = Placed {
                        monitor: desk.monitor.clone(),
                        spot: None,
                    };
                    desk.spots.insert(name.clone(), placed.clone());
                    changes.push(Change::Set(name.clone(), placed));
                }
            }
            changed = !changes.is_empty();
            changes
        });
        if changed {
            self.arrange(self.tab);
        }
    }

    /// Moves selected icons to another monitor, letting that monitor settle them into free cells.
    pub(super) fn move_to_monitor(&mut self, files: &[PathBuf], target: &str) {
        let names: Vec<String> = files
            .iter()
            .filter_map(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .collect();
        if names.is_empty() {
            return;
        }
        let target = target.to_owned();
        self.change_desk(false, |desk, _, _| {
            names
                .iter()
                .map(|name| {
                    let placed = Placed {
                        monitor: Some(target.clone()),
                        spot: None,
                    };
                    desk.spots.insert(name.clone(), placed.clone());
                    Change::Set(name.clone(), placed)
                })
                .collect()
        });
        self.arrange(self.tab);
    }

    /// A renamed file stays where it is, on the same monitor.
    pub(super) fn keep_spot(&mut self, from: &Path, name: &str) {
        let old = from.file_name().map(|n| n.to_string_lossy().into_owned());
        self.change_desk(false, |desk, _, _| {
            let Some(placed) = old.and_then(|old| desk.spots.get(&old).cloned()) else {
                return Vec::new();
            };
            if desk.spots.insert(name.to_owned(), placed.clone()) != Some(placed.clone()) {
                vec![Change::Set(name.to_owned(), placed)]
            } else {
                Vec::new()
            }
        });
    }

    /// Lets go of dragged icons beside a folder.
    pub(super) fn drop_icons(&mut self, files: &[PathBuf], from: Point, cx: &Cx) {
        let (to, size) = (cx.mouse_position(), cx.viewport());
        let by = (
            ((to.x - from.x) / TILE).round() as i32,
            ((to.y - from.y) / TILE_HEIGHT).round() as i32,
        );
        if by == (0, 0) {
            return;
        }
        let places = self.desk_places(size);
        let shown = self.here().shown.iter().enumerate();
        let moved: Vec<usize> = shown
            .filter(|(_, e)| files.contains(&e.path))
            .map(|(at, _)| at)
            .collect();
        let tab = self.here_mut();
        tab.selected = files.iter().cloned().collect();
        tab.cursor = moved.first().copied();
        tab.anchor = tab.cursor;
        self.change_desk(false, |desk, names, _| {
            desk.shift(names, &places, &moved, by, cells(size))
        });
    }

    pub(super) fn steer_desk(&mut self, key: Key, extend: bool, cx: &Cx) {
        let places = self.desk_places(cx.viewport());
        let Some(last) = places.len().checked_sub(1) else {
            return;
        };
        let to = match (key, self.here().cursor) {
            (Key::Home, _) => Some(0),
            (Key::End, _) => Some(last),
            (Key::Up | Key::Down | Key::Left | Key::Right, None) => Some(0),
            (key, Some(from)) => beside(&places, from.min(last), key),
            _ => None,
        };
        if let Some(to) = to {
            self.point_at(to, extend);
        }
    }

    pub(super) fn desk_part(&mut self, cx: &mut Cx) -> Element {
        let size = cx.viewport();
        let view = Rect::new(0.0, 0.0, size.width, size.height);
        let places = self.desk_places(size);
        self.change_desk(true, |desk, names, all| desk.settle(names, &places, all));
        let area = scroll_y(SCROLL).full_size().takes_text();
        let mut icons = div().full_width().height(size.height);
        let mut touched = false;
        for (at, spot) in places.iter().enumerate() {
            let entry = self.here().shown[at].clone();
            let rect = rect(*spot);
            let id = item_id(&entry);
            let dropping = entry.dir && self.drop_here(cx, id, &entry.path);
            let icon = ornate(|| self.tile(&entry, at, dropping))
                .absolute(rect.x, rect.y)
                .size(rect.width, rect.height)
                .id(id)
                .interactive();
            touched |= cx.just_pressed() == id;
            self.item_clicks(&icon, &entry, at, cx);
            icons = icons.child(icon);
        }
        let boxed = std::cell::Cell::new(None);
        let under = |area: Rect| {
            boxed.set(Some(area));
            self::touched(&places, area)
        };
        if let Some(band) = self.band(under, view, 0.0, cx) {
            icons = icons.child(band);
        }
        self.box_across(boxed.get());
        if let Some(band) = self.their_box() {
            icons = icons.child(band);
        }
        if !touched {
            let drawing = self.band.is_some();
            self.empty_clicks(&area, view, 0.0, cx);
            if !drawing && self.band.is_some() {
                self.find_monitors();
            }
        }
        area.child(icons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_remembered_and_new_files_take_free_ones() {
        let mut desk = Desk::parse("1 0 b c.txt\nx y z\n9 9 far\n1 0 twin\n");
        let names = ["a", "b c.txt", "far", "twin"];
        let places = desk.places(&names, (3, 2));
        assert_eq!(places, [(0, 0), (1, 0), (0, 1), (1, 1)]);
        assert!(!desk.settle(&names, &places, &names).is_empty());
        // On a larger monitor it is where the owner put it again.
        assert_eq!(desk.places(&names, (12, 12))[2], (9, 9));
        assert_eq!(desk.places(&["new", "a"], (3, 2)), [(0, 1), (0, 0)]);
        assert_eq!(Desk::parse(&desk.text()).spots, desk.spots);
        assert_eq!(desk.places(&names, (1, 2))[3], (0, 1));
    }

    #[test]
    fn moved_icons_keep_out_of_the_others() {
        let mut desk = Desk::default();
        let names = ["a", "b", "c"];
        let places = desk.places(&names, (4, 4));
        desk.shift(&names, &places, &[0, 1], (0, 2), (4, 4));
        assert_eq!(
            desk.spots["a"].spot,
            Some((0, 1)),
            "the nearest place beside c"
        );
        assert_eq!(desk.spots["b"].spot, Some((0, 3)));
        desk.shift(&names, &places, &[2], (-5, 90), (4, 4));
        assert_eq!(desk.spots["c"].spot, Some((0, 3)));
    }

    #[test]
    fn arrows_go_to_the_icon_that_is_there() {
        let places = [(0, 0), (0, 2), (3, 0), (1, 5)];
        assert_eq!(beside(&places, 0, Key::Down), Some(1));
        assert_eq!(beside(&places, 0, Key::Right), Some(2));
        assert_eq!(beside(&places, 2, Key::Left), Some(0));
        assert_eq!(beside(&places, 0, Key::Up), None);
    }

    #[test]
    fn each_icon_belongs_to_one_monitor_and_falls_back_when_unplugged() {
        let saved = "@DP-6 0 0 oled.txt\n@DP-5 2 1 side.txt\n@DP-5 - pending.txt\n1 0 legacy.txt\n";
        let primary = Desk::for_monitor("DP-6", &["DP-6", "DP-5"], saved);
        let secondary = Desk::for_monitor("DP-5", &["DP-6", "DP-5"], saved);

        for (name, on_primary, on_secondary) in [
            ("oled.txt", true, false),
            ("side.txt", false, true),
            ("pending.txt", false, true),
            ("legacy.txt", true, false),
            ("brand-new.txt", true, false),
        ] {
            assert_eq!(primary.owns(name), on_primary, "primary {name}");
            assert_eq!(secondary.owns(name), on_secondary, "secondary {name}");
        }
        assert_eq!(Desk::parse(&primary.text()).spots, primary.spots);

        // When DP-5 is unplugged, its icons fall back to DP-6 without losing their DP-5 place.
        let mut alone = Desk::for_monitor("DP-6", &["DP-6"], saved);
        assert!(alone.owns("side.txt"));
        let names = ["oled.txt", "side.txt"];
        let places = alone.places(&names, (4, 4));
        assert_eq!(places[0], (0, 0));
        assert_ne!(places[1], (0, 0));
        alone.settle(&names, &places, &names);
        assert_eq!(alone.spots["side.txt"].monitor.as_deref(), Some("DP-5"));
        assert_eq!(alone.spots["side.txt"].spot, Some((2, 1)));
    }

    #[test]
    fn monitors_put_the_origin_first() {
        let list = [
            Monitor {
                name: "DP-5".into(),
                position: (2560, 0),
                ..Default::default()
            },
            Monitor {
                name: "DP-6".into(),
                position: (0, 0),
                ..Default::default()
            },
        ];
        assert_eq!(order_monitors(&list), ["DP-6", "DP-5"]);
    }

    #[test]
    fn concurrent_saves_merge_without_overwriting_claims() {
        let dir = std::env::temp_dir().join(format!("tess-desk-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("desktop-icons");

        save_changes(
            &file,
            vec![Change::Set(
                "work".into(),
                Placed {
                    monitor: Some("DP-5".into()),
                    spot: None,
                },
            )],
            None,
        );
        // A stale settle from DP-6 must not overwrite DP-5's claim.
        save_changes(
            &file,
            vec![Change::Settle(
                "work".into(),
                Placed {
                    monitor: Some("DP-6".into()),
                    spot: Some((0, 0)),
                },
            )],
            None,
        );
        // A concurrent drag on DP-6 merges beside DP-5's entry.
        save_changes(
            &file,
            vec![Change::Set(
                "other".into(),
                Placed {
                    monitor: Some("DP-6".into()),
                    spot: Some((3, 1)),
                },
            )],
            None,
        );
        let parsed = Desk::parse(&std::fs::read_to_string(&file).expect("saved"));
        assert_eq!(parsed.spots["work"].monitor.as_deref(), Some("DP-5"));
        assert_eq!(parsed.spots["work"].spot, None);
        assert_eq!(parsed.spots["other"].monitor.as_deref(), Some("DP-6"));
        assert_eq!(parsed.spots["other"].spot, Some((3, 1)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_named_single_monitor_section_shows_every_icon() {
        assert!(!single_monitor("[desktop]\nmonitor = all\n", "desktop"));
        assert!(!single_monitor("[desktop]\n", "desktop"));
        assert!(!single_monitor("[desktop]\nmonitor = any\n", "desktop"));
        assert!(single_monitor("[desktop]\nmonitor = DP-5\n", "desktop"));
        let mut desk = Desk::for_monitor("DP-5", &["DP-6", "DP-5"], "@DP-6 0 0 a.txt\n");
        desk.solo = true;
        assert!(desk.owns("a.txt") && desk.owns("new.txt"));
        assert!(desk.other_monitors().is_empty());
    }
}

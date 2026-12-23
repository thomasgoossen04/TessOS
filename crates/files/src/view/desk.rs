//! The icons on the desktop: the files of one folder over the whole monitor, each where the owner
//! put it. Selecting, menus, dialogs and dragging are the window's own.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use g1::ui::{Cx, Element, Key, Point, Rect, Size, div, scroll_y};
use g1::uic::ornate;

use super::list::{SCROLL, TILE, TILE_HEIGHT, item_id};
use super::{Act, Files, Where};
use crate::paths;

const MARGIN: f32 = 12.0;
/// Places of files that are gone are kept up to this many, for when a file comes back.
const KEPT: usize = 500;

/// A place on the desktop: the column from the left and the row from the top.
type Spot = (u32, u32);

/// Where the owner put the icons.
#[derive(Default)]
pub(crate) struct Desk {
    spots: HashMap<String, Spot>,
    /// Where they are kept; tests keep them nowhere.
    file: Option<PathBuf>,
    /// Names are shown with their extension.
    pub(super) extensions: bool,
}

impl Desk {
    pub(crate) fn load() -> Desk {
        let file = paths::state().join("tessos/desktop-icons");
        Desk {
            file: Some(file.clone()),
            extensions: tess_shell::option("extensions").is_some_and(|on| on == "true"),
            ..Desk::parse(&std::fs::read_to_string(file).unwrap_or_default())
        }
    }

    /// Lines of `<column> <row> <name>`.
    fn parse(text: &str) -> Desk {
        let spots = text.lines().filter_map(|line| {
            let mut parts = line.splitn(3, ' ');
            let spot = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            Some((parts.next()?.to_owned(), spot))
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
            .map(|(name, (x, y))| format!("{x} {y} {name}\n"))
            .collect();
        lines.sort();
        lines.concat()
    }

    /// A place for each of `names`. One without a place of its own, or whose place is taken or off
    /// this monitor, gets the first free one, down and then to the right. What doesn't fit at all
    /// lies on the last place.
    fn places(&self, names: &[&str], (cols, rows): Spot) -> Vec<Spot> {
        let mut taken = HashSet::new();
        let mut places: Vec<Option<Spot>> = names
            .iter()
            .map(|name| {
                let spot = *self.spots.get(*name)?;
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
    /// Returns whether there were any.
    fn settle(&mut self, names: &[&str], places: &[Spot]) -> bool {
        let before = self.spots.len();
        for (name, place) in names.iter().zip(places) {
            if !self.spots.contains_key(*name) {
                self.spots.insert((*name).to_owned(), *place);
            }
        }
        if self.spots.len() > KEPT.max(names.len()) {
            let here: HashSet<&str> = names.iter().copied().collect();
            self.spots.retain(|name, _| here.contains(name.as_str()));
        }
        self.spots.len() != before
    }

    /// Moves the files at `moved` by some columns and rows, to the nearest free places.
    fn shift(
        &mut self,
        names: &[&str],
        places: &[Spot],
        moved: &[usize],
        by: (i32, i32),
        (cols, rows): Spot,
    ) {
        let mut taken: HashSet<Spot> = (0..names.len())
            .filter(|at| !moved.contains(at))
            .map(|at| places[at])
            .collect();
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
            self.spots.insert(names[at].to_owned(), nearest);
        }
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

    fn desk_places(&self, size: Size) -> Vec<Spot> {
        let names: Vec<&str> = self.here().shown.iter().map(|e| e.name.as_str()).collect();
        self.desk
            .as_ref()
            .map(|desk| desk.places(&names, cells(size)))
            .unwrap_or_default()
    }

    /// Changes the places of the shown files and keeps them for the next login.
    fn change_desk(&mut self, change: impl FnOnce(&mut Desk, &[&str]) -> bool) {
        let shown = std::mem::take(&mut self.here_mut().shown);
        let names: Vec<&str> = shown.iter().map(|e| e.name.as_str()).collect();
        if let Some(desk) = &mut self.desk
            && change(desk, &names)
            && let Some(file) = desk.file.clone()
        {
            let text = desk.text();
            self.work.run(move |_| {
                // The icons keep their places until the next login either way.
                let _ = g1::fs::write_atomic(file, text.as_bytes());
            });
        }
        self.here_mut().shown = shown;
    }

    /// Puts the icons in the order of their names.
    pub(super) fn arrange_desk(&mut self) {
        self.change_desk(|desk, names| {
            for name in names {
                desk.spots.remove(*name);
            }
            true
        });
    }

    /// A renamed file stays where it is.
    pub(super) fn keep_spot(&mut self, from: &Path, name: &str) {
        let old = from.file_name().map(|n| n.to_string_lossy().into_owned());
        self.change_desk(|desk, _| {
            let spot = old.and_then(|old| desk.spots.get(&old).copied());
            spot.is_some_and(|spot| desk.spots.insert(name.to_owned(), spot) != Some(spot))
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
        self.change_desk(|desk, names| {
            desk.shift(names, &places, &moved, by, cells(size));
            true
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
        self.change_desk(|desk, names| desk.settle(names, &places));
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
        let under = |area: Rect| {
            let all = places.iter().enumerate();
            all.filter(|(_, spot)| !rect(**spot).intersect(area).is_empty())
                .map(|(at, _)| at)
                .collect()
        };
        if let Some(band) = self.band(under, view, 0.0, cx) {
            icons = icons.child(band);
        }
        if !touched {
            self.empty_clicks(&area, view, 0.0, cx);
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
        assert!(desk.settle(&names, &places));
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
        assert_eq!(desk.spots["a"], (0, 1), "the nearest place beside c");
        assert_eq!(desk.spots["b"], (0, 3));
        desk.shift(&names, &places, &[2], (-5, 90), (4, 4));
        assert_eq!(desk.spots["c"], (0, 3));
    }

    #[test]
    fn arrows_go_to_the_icon_that_is_there() {
        let places = [(0, 0), (0, 2), (3, 0), (1, 5)];
        assert_eq!(beside(&places, 0, Key::Down), Some(1));
        assert_eq!(beside(&places, 0, Key::Right), Some(2));
        assert_eq!(beside(&places, 2, Key::Left), Some(0));
        assert_eq!(beside(&places, 0, Key::Up), None);
    }
}

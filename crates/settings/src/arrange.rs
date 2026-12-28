//! How the monitors lie beside each other: the map on the Displays page they are dragged on, and
//! the places it gives them. Monitors always touch and never overlap, since the mouse can't cross
//! a gap and Hyprland reports an overlap as an error.

use g1::ui::{Cursor, Cx, Element, column, div, label};
use g1::uic::tr;
use g1::uic::{current_theme, settings_section};

use crate::view::CONTENT_MIN;

const MAP: &str = "display-map";
const MAP_HEIGHT: f32 = 240.0;
/// The share of the map the monitors fill, which leaves room to drag one to any side.
const FILL: f32 = 0.7;
/// How far the mouse moves before a press is a drag.
const SLIP: f32 = 4.0;

/// A monitor's place in the desktop, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

impl Area {
    fn right(&self) -> i32 {
        self.x + self.width
    }

    fn bottom(&self) -> i32 {
        self.y + self.height
    }

    /// The gaps between the two along each axis, negative where they share a stretch of it.
    fn gaps(&self, other: &Area) -> (i32, i32) {
        (
            self.x.max(other.x) - self.right().min(other.right()),
            self.y.max(other.y) - self.bottom().min(other.bottom()),
        )
    }

    fn overlaps(&self, other: &Area) -> bool {
        let (x, y) = self.gaps(other);
        x < 0 && y < 0
    }

    /// Whether they share a stretch of an edge, which the mouse can cross.
    fn touches(&self, other: &Area) -> bool {
        let (x, y) = self.gaps(other);
        (x == 0 && y < 0) || (y == 0 && x < 0)
    }
}

/// Where a stretch of `len` near `at` goes along the edge from `start` that is `edge` long: with a
/// quarter of the shorter one shared, and lined up when it nearly is.
fn along(at: i32, len: i32, start: i32, edge: i32) -> i32 {
    let short = len.min(edge);
    let at = at.clamp(start - len + short / 4, start + edge - short / 4);
    [start, start + edge - len, start + (edge - len) / 2]
        .into_iter()
        .filter(|line| (line - at).abs() <= short / 8)
        .min_by_key(|line| (line - at).abs())
        .unwrap_or(at)
}

/// `area` moved to the nearest place where it touches one of `others` and overlaps none.
fn snap(area: Area, others: &[Area]) -> Area {
    let mut best: Option<(f32, Area)> = None;
    for other in others {
        let mut ys = vec![along(area.y, area.height, other.y, other.height)];
        let mut xs = vec![along(area.x, area.width, other.x, other.width)];
        // Next to a third monitor, for when that one is in the way.
        for third in others {
            ys.extend([third.y - area.height, third.bottom()]);
            xs.extend([third.x - area.width, third.right()]);
        }
        let beside = ys
            .iter()
            .flat_map(|y| [(other.x - area.width, *y), (other.right(), *y)]);
        let stacked = xs
            .iter()
            .flat_map(|x| [(*x, other.y - area.height), (*x, other.bottom())]);
        for (x, y) in beside.chain(stacked) {
            let place = Area { x, y, ..area };
            if !place.touches(other) || others.iter().any(|o| place.overlaps(o)) {
                continue;
            }
            // In parts of the monitors' size: a wide one dropped on another goes to the side its
            // middle is on, although above and below are fewer pixels away.
            let dx = (x - area.x) as f32 / (area.width + other.width).max(1) as f32;
            let dy = (y - area.y) as f32 / (area.height + other.height).max(1) as f32;
            let far = dx * dx + dy * dy;
            if best.is_none_or(|(least, _)| far < least) {
                best = Some((far, place));
            }
        }
    }
    best.map_or(area, |(_, place)| place)
}

/// Brings the monitors together around `fixed`, which stays: the ones that already touch stay too.
fn join(areas: &mut [Area], fixed: usize) {
    let mut placed = vec![areas[fixed]];
    let mut left: Vec<usize> = (0..areas.len()).filter(|i| *i != fixed).collect();
    while !left.is_empty() {
        let fits = |i: &usize| {
            placed.iter().any(|p| areas[*i].touches(p))
                && !placed.iter().any(|p| areas[*i].overlaps(p))
        };
        let distance = |i: &usize| {
            let gap = |p: &Area| {
                let (x, y) = areas[*i].gaps(p);
                x.max(0) + y.max(0)
            };
            placed.iter().map(gap).min().unwrap_or(0)
        };
        let next = left.iter().position(fits).unwrap_or_else(|| {
            (0..left.len())
                .min_by_key(|at| distance(&left[*at]))
                .unwrap_or(0)
        });
        let i = left.remove(next);
        if !fits(&i) {
            areas[i] = snap(areas[i], &placed);
        }
        placed.push(areas[i]);
    }
}

/// Moves all of them so that the desktop starts at 0, 0.
fn from_origin(areas: &mut [Area]) {
    let x = areas.iter().map(|a| a.x).min().unwrap_or(0);
    let y = areas.iter().map(|a| a.y).min().unwrap_or(0);
    for area in areas {
        area.x -= x;
        area.y -= y;
    }
}

/// Puts the monitor `moved` down where its area is: it goes to the nearest free side of another, and
/// the others close the gap it left.
fn drop_at(areas: &mut [Area], moved: usize) {
    let others: Vec<Area> = (0..areas.len())
        .filter(|i| *i != moved)
        .map(|i| areas[i])
        .collect();
    areas[moved] = snap(areas[moved], &others);
    join(areas, moved);
}

/// Gives the monitor `changed` a new size. The ones right of it and below it stay there.
pub(crate) fn resize(areas: &mut [Area], changed: usize, width: i32, height: i32) {
    let old = areas[changed];
    for area in areas.iter_mut() {
        if area.x >= old.right() {
            area.x += width - old.width;
        }
        if area.y >= old.bottom() {
            area.y += height - old.height;
        }
    }
    areas[changed] = Area {
        width,
        height,
        ..old
    };
    join(areas, changed);
    from_origin(areas);
}

/// The map of the monitors. Dragging one shows where all of them would go, and letting it go
/// changes `areas`. `names` are each monitor's connector and description.
pub(crate) fn map(
    cx: &mut Cx,
    names: &[(&str, &str)],
    areas: &mut [Area],
    locked: bool,
) -> Element {
    let ids: Vec<String> = (0..areas.len()).map(|i| format!("{MAP}-{i}")).collect();
    let map_width = cx.rect_of(MAP).map(|r| r.width).unwrap_or_else(|| {
        cx.request_redraw();
        CONTENT_MIN - 56.0
    });

    // The scale comes from the places before the drag, so the map holds still during it.
    let left = areas.iter().map(|a| a.x).min().unwrap_or(0);
    let top = areas.iter().map(|a| a.y).min().unwrap_or(0);
    let width = (areas.iter().map(Area::right).max().unwrap_or(0) - left).max(1) as f32;
    let height = (areas.iter().map(Area::bottom).max().unwrap_or(0) - top).max(1) as f32;
    let scale = (map_width * FILL / width).min(MAP_HEIGHT * FILL / height);
    let origin = (
        (map_width - width * scale) / 2.0 - left as f32 * scale,
        (MAP_HEIGHT - height * scale) / 2.0 - top as f32 * scale,
    );

    let mut shown = areas.to_vec();
    let mut held = None;
    if !locked {
        for (i, id) in ids.iter().enumerate() {
            let Some(drag) = cx.drag(id.as_str()) else {
                continue;
            };
            let moved = drag.moved();
            if moved.x.hypot(moved.y) < SLIP {
                continue;
            }
            shown[i].x += (moved.x / scale).round() as i32;
            shown[i].y += (moved.y / scale).round() as i32;
            let at = shown[i];
            drop_at(&mut shown, i);
            if drag.released {
                areas.copy_from_slice(&shown);
                from_origin(areas);
                cx.request_redraw();
            } else {
                held = Some((i, at));
            }
            break;
        }
    }

    let theme = current_theme();
    let colors = theme.colors();
    let place = |area: &Area| {
        // A pixel on each side keeps neighbours apart.
        div()
            .absolute(
                origin.0 + area.x as f32 * scale + 1.0,
                origin.1 + area.y as f32 * scale + 1.0,
            )
            .size(
                (area.width as f32 * scale - 2.0).max(1.0),
                (area.height as f32 * scale - 2.0).max(1.0),
            )
            .rounded(6.0)
    };
    let tile = |i: usize, area: &Area, held: bool| {
        let (name, description) = names[i];
        let cursor = match (locked, held) {
            (true, _) => Cursor::Default,
            (false, true) => Cursor::Grabbing,
            (false, false) => Cursor::Grab,
        };
        let edge = if held {
            colors.accent
        } else {
            theme.palette.muted
        };
        place(area)
            .id(ids[i].as_str())
            .cursor(cursor)
            .clip()
            .padding(8.0)
            .background(theme.palette.field)
            .border(if held { 2.0 } else { 1.0 }, edge)
            .child(
                column()
                    .full_width()
                    .gap(2.0)
                    .child(label(name).text_color(theme.palette.text).truncate())
                    .child(
                        label(description)
                            .text_size(11.5)
                            .text_color(theme.palette.muted)
                            .truncate(),
                    ),
            )
    };
    let mut canvas = div().id(MAP).full_width().height(MAP_HEIGHT).clip();
    for (i, area) in shown.iter().enumerate() {
        canvas = canvas.child(match held {
            Some((h, _)) if h == i => place(area).background(colors.accent).opacity(0.35),
            _ => tile(i, area, false),
        });
    }
    if let Some((i, at)) = held {
        canvas = canvas.child(tile(i, &at, true));
    }
    settings_section(
        &tr!("Arrangement"),
        &tr!("Drag the displays to where they stand on your desk."),
        vec![canvas],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, width: i32, height: i32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    fn places(areas: &[Area]) -> Vec<(i32, i32)> {
        areas.iter().map(|a| (a.x, a.y)).collect()
    }

    /// `areas` after the monitor `i` is dropped with its corner at `to`.
    fn dropped(mut areas: Vec<Area>, i: usize, to: (i32, i32)) -> Vec<(i32, i32)> {
        (areas[i].x, areas[i].y) = to;
        drop_at(&mut areas, i);
        from_origin(&mut areas);
        places(&areas)
    }

    fn pair() -> Vec<Area> {
        vec![area(0, 0, 2560, 1440), area(2560, 0, 2560, 1440)]
    }

    #[test]
    fn two_monitors_swap() {
        assert_eq!(dropped(pair(), 0, (2900, 100)), [(2560, 0), (0, 0)]);
        assert_eq!(dropped(pair(), 0, (9000, -300)), [(2560, 0), (0, 300)]);
        assert_eq!(dropped(pair(), 1, (-400, -90)), [(2560, 0), (0, 0)]);
    }

    #[test]
    fn a_monitor_goes_above_and_below() {
        assert_eq!(dropped(pair(), 1, (100, -1300)), [(0, 1440), (0, 0)]);
        assert_eq!(dropped(pair(), 1, (1000, 1500)), [(0, 0), (1000, 1440)]);
    }

    #[test]
    fn a_monitor_put_back_changes_nothing() {
        assert_eq!(dropped(pair(), 1, (2700, 60)), [(0, 0), (2560, 0)]);
    }

    #[test]
    fn the_others_close_the_gap() {
        let row = vec![
            area(0, 0, 1000, 1000),
            area(1000, 0, 1000, 1000),
            area(2000, 0, 1000, 1000),
        ];
        assert_eq!(
            dropped(row, 1, (3100, 0)),
            [(0, 0), (2000, 0), (1000, 0)],
            "the middle one moved to the end"
        );
    }

    #[test]
    fn a_resized_monitor_keeps_its_neighbours_on_their_sides() {
        let mut areas = pair();
        resize(&mut areas, 0, 5120, 1440);
        assert_eq!(places(&areas), [(0, 0), (5120, 0)]);
        resize(&mut areas, 0, 1440, 2560);
        assert_eq!(places(&areas), [(0, 0), (1440, 0)]);
        resize(&mut areas, 1, 1280, 720);
        assert_eq!(places(&areas), [(0, 0), (1440, 0)]);
    }

    #[test]
    fn wherever_one_is_dropped_all_touch_and_none_overlap() {
        let start = [
            area(0, 0, 2560, 1440),
            area(2560, 200, 1080, 1920),
            area(3640, 0, 1920, 1080),
            area(300, 1440, 1536, 960),
        ];
        for moved in 0..start.len() {
            for x in (-6000..9000).step_by(370) {
                for y in (-4000..5000).step_by(290) {
                    let mut areas = start;
                    (areas[moved].x, areas[moved].y) = (x, y);
                    drop_at(&mut areas, moved);
                    let mut reached = vec![0];
                    while let Some(next) = (0..areas.len()).find(|i| {
                        !reached.contains(i)
                            && reached.iter().any(|r| areas[*i].touches(&areas[*r]))
                    }) {
                        reached.push(next);
                    }
                    assert_eq!(reached.len(), areas.len(), "{moved} at {x}, {y}: {areas:?}");
                    for i in 0..areas.len() {
                        for j in 0..i {
                            assert!(!areas[i].overlaps(&areas[j]), "{moved} at {x}, {y}");
                        }
                    }
                }
            }
        }
    }
}

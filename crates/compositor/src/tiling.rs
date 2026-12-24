//! Where the tiled windows of a workspace go: in halves of halves (dwindle) or in columns on a strip
//! that scrolls.

use crate::desk::{Dir, Rect, WinId};

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Leaf(WinId),
    Split {
        /// The part of the first child.
        ratio: f64,
        parts: Box<[Node; 2]>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Column {
    /// Of the width of the monitor.
    pub(crate) width: f64,
    pub(crate) wins: Vec<WinId>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tiling {
    Dwindle(Option<Root>),
    Scrolling { columns: Vec<Column>, offset: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Root(Node);

impl Tiling {
    pub(crate) fn new(scrolling: bool) -> Tiling {
        if scrolling {
            Tiling::Scrolling {
                columns: Vec::new(),
                offset: 0.,
            }
        } else {
            Tiling::Dwindle(None)
        }
    }

    pub(crate) fn is_scrolling(&self) -> bool {
        matches!(self, Tiling::Scrolling { .. })
    }

    /// In the order they were placed, from the left and the top.
    pub(crate) fn windows(&self) -> Vec<WinId> {
        let mut found = Vec::new();
        match self {
            Tiling::Dwindle(root) => {
                if let Some(Root(node)) = root {
                    node.collect(&mut found);
                }
            }
            Tiling::Scrolling { columns, .. } => {
                found.extend(columns.iter().flat_map(|c| &c.wins));
            }
        }
        found
    }

    /// Puts `win` beside `near`, in the half of it where `after` says.
    pub(crate) fn insert(&mut self, win: WinId, near: Option<WinId>, after: bool, width: f64) {
        match self {
            Tiling::Dwindle(root) => match root {
                None => *root = Some(Root(Node::Leaf(win))),
                Some(Root(node)) => {
                    let near = near.filter(|id| node.has(*id));
                    match near.or_else(|| node.last()) {
                        Some(near) => node.split(near, win, after),
                        None => *node = Node::Leaf(win),
                    }
                }
            },
            Tiling::Scrolling { columns, .. } => {
                let near = near.and_then(|id| columns.iter().position(|c| c.wins.contains(&id)));
                let at = near.map_or(columns.len(), |at| at + 1);
                columns.insert(
                    at,
                    Column {
                        width,
                        wins: vec![win],
                    },
                );
            }
        }
    }

    pub(crate) fn remove(&mut self, win: WinId) {
        match self {
            Tiling::Dwindle(root) => {
                *root = root
                    .take()
                    .and_then(|Root(node)| node.without(win))
                    .map(Root);
            }
            Tiling::Scrolling { columns, .. } => {
                for column in columns.iter_mut() {
                    column.wins.retain(|id| *id != win);
                }
                columns.retain(|c| !c.wins.is_empty());
            }
        }
    }

    pub(crate) fn swap(&mut self, a: WinId, b: WinId) {
        let change = |id: &mut WinId| {
            if *id == a {
                *id = b;
            } else if *id == b {
                *id = a;
            }
        };
        match self {
            Tiling::Dwindle(Some(Root(node))) => node.each(&change),
            Tiling::Dwindle(None) => {}
            Tiling::Scrolling { columns, .. } => {
                columns
                    .iter_mut()
                    .flat_map(|c| &mut c.wins)
                    .for_each(change);
            }
        }
    }

    /// Moves the border of `win` that a drag holds by a part of `area`.
    pub(crate) fn resize(&mut self, win: WinId, area: Rect, edges: Edges, dx: f64, dy: f64) {
        match self {
            Tiling::Dwindle(Some(Root(node))) => {
                node.resize(win, area, edges, dx, dy);
            }
            Tiling::Dwindle(None) => {}
            Tiling::Scrolling { columns, .. } => {
                let by = if edges.left { -dx } else { dx };
                if let Some(column) = columns.iter_mut().find(|c| c.wins.contains(&win)) {
                    column.width = (column.width + by / f64::from(area.w.max(1))).clamp(0.1, 1.);
                }
            }
        }
    }

    /// The window that comes after `win` that way in the order of the strip.
    pub(crate) fn beside(&self, win: WinId, dir: Dir) -> Option<WinId> {
        let Tiling::Scrolling { columns, .. } = self else {
            return None;
        };
        let at = columns.iter().position(|c| c.wins.contains(&win))?;
        let row = columns[at].wins.iter().position(|id| *id == win)?;
        match dir {
            Dir::Left | Dir::Right => {
                let next = if dir == Dir::Left {
                    at.checked_sub(1)?
                } else {
                    at + 1
                };
                let wins = &columns.get(next)?.wins;
                wins.get(row).or(wins.last()).copied()
            }
            Dir::Up => columns[at].wins.get(row.checked_sub(1)?).copied(),
            Dir::Down => columns[at].wins.get(row + 1).copied(),
        }
    }

    /// Moves the column of `win`, or `win` inside of it.
    pub(crate) fn shift(&mut self, win: WinId, dir: Dir) -> bool {
        let Tiling::Scrolling { columns, .. } = self else {
            return false;
        };
        let Some(at) = columns.iter().position(|c| c.wins.contains(&win)) else {
            return false;
        };
        let step = |at: usize, len: usize| match dir {
            Dir::Left | Dir::Up => at.checked_sub(1),
            Dir::Right | Dir::Down => (at + 1 < len).then_some(at + 1),
        };
        match dir {
            Dir::Left | Dir::Right => match step(at, columns.len()) {
                Some(to) => columns.swap(at, to),
                None => return false,
            },
            Dir::Up | Dir::Down => {
                let wins = &mut columns[at].wins;
                let row = wins.iter().position(|id| *id == win).unwrap_or(0);
                match step(row, wins.len()) {
                    Some(to) => wins.swap(row, to),
                    None => return false,
                }
            }
        }
        true
    }

    /// A message of the scrolling layout, as Hyprland names them.
    pub(crate) fn message(&mut self, win: Option<WinId>, message: &str) -> Result<(), String> {
        const WIDTHS: [f64; 4] = [0.333, 0.5, 0.667, 1.];
        let (name, argument) = message.split_once(' ').unwrap_or((message, ""));
        let argument = argument.trim();
        let Tiling::Scrolling { columns, offset } = self else {
            return match name {
                "togglesplit" | "swapsplit" | "preselect" | "splitratio" => Ok(()),
                _ => Err(format!("the layout has no message `{name}`")),
            };
        };
        let at = win.and_then(|win| columns.iter().position(|c| c.wins.contains(&win)));
        let number = |text: &str| {
            text.parse::<f64>()
                .map_err(|_| format!("`{text}` is no number"))
        };
        match (name, at) {
            ("colresize", _) if argument.starts_with("all ") => {
                let width = number(argument[4..].trim())?;
                columns
                    .iter_mut()
                    .for_each(|c| c.width = width.clamp(0.1, 1.));
            }
            ("colresize", Some(at)) => {
                let width = columns[at].width;
                columns[at].width = match argument {
                    "+conf" => WIDTHS
                        .into_iter()
                        .find(|w| *w > width + 0.01)
                        .unwrap_or(WIDTHS[0]),
                    "-conf" => WIDTHS
                        .into_iter()
                        .rev()
                        .find(|w| *w < width - 0.01)
                        .unwrap_or(WIDTHS[3]),
                    text if text.starts_with(['+', '-']) => width + number(text)?,
                    text => number(text)?,
                }
                .clamp(0.1, 1.);
            }
            ("swapcol", Some(at)) => {
                let len = columns.len();
                let to = if argument.starts_with('l') {
                    (at + len - 1) % len
                } else {
                    (at + 1) % len
                };
                columns.swap(at, to);
            }
            ("promote", Some(at)) if columns[at].wins.len() > 1 => {
                let width = columns[at].width;
                if let Some(win) = win {
                    columns[at].wins.retain(|id| *id != win);
                    let wins = vec![win];
                    columns.insert(at + 1, Column { width, wins });
                }
            }
            // Takes the window of the next column in under this one, or the last one out.
            ("consume", Some(at)) if at + 1 < columns.len() => {
                let taken = columns.remove(at + 1);
                columns[at].wins.extend(taken.wins);
            }
            ("expel", Some(at)) if columns[at].wins.len() > 1 => {
                let width = columns[at].width;
                if let Some(win) = columns[at].wins.pop() {
                    let wins = vec![win];
                    columns.insert(at + 1, Column { width, wins });
                }
            }
            ("move", _) => {
                *offset += number(argument.trim_start_matches('+').trim_end_matches("col"))
                    .unwrap_or_default();
            }
            ("fit", _) if argument.starts_with("all") || argument.starts_with("visible") => {
                let width = 1. / columns.len().max(1) as f64;
                columns.iter_mut().for_each(|c| c.width = width.max(0.1));
            }
            ("promote" | "consume" | "expel" | "colresize" | "swapcol" | "fit" | "focus", _) => {}
            _ => return Err(format!("the layout has no message `{name}`")),
        }
        Ok(())
    }

    /// The part of `area` each window gets, before gaps. In the scrolling layout the strip moves so
    /// that `focus` is in view.
    pub(crate) fn place(&mut self, area: Rect, focus: Option<WinId>) -> Vec<(WinId, Rect)> {
        let mut out = Vec::new();
        match self {
            Tiling::Dwindle(root) => {
                if let Some(Root(node)) = root {
                    node.place(area, &mut out);
                }
            }
            Tiling::Scrolling { columns, offset } => {
                let full = f64::from(area.w);
                // One column has the monitor to itself.
                let alone = columns.len() == 1;
                let width = |c: &Column| (if alone { 1. } else { c.width }) * full;
                let total: f64 = columns.iter().map(width).sum();
                if total <= full {
                    *offset = (total - full) / 2.;
                } else {
                    let mut left = 0.;
                    for column in columns.iter() {
                        let width = width(column);
                        if focus.is_some_and(|win| column.wins.contains(&win)) {
                            *offset = offset.clamp((left + width - full).min(left), left);
                        }
                        left += width;
                    }
                    *offset = offset.clamp(0., total - full);
                }
                let mut left = -*offset;
                for column in columns.iter() {
                    let right = left + width(column);
                    let (x0, x1) = (left.round() as i32, right.round() as i32);
                    let rows = column.wins.len() as i32;
                    for (row, win) in (0i32..).zip(&column.wins) {
                        let (y0, y1) = (area.h * row / rows, area.h * (row + 1) / rows);
                        let rect = Rect::new(area.x + x0, area.y + y0, x1 - x0, y1 - y0);
                        out.push((*win, rect));
                    }
                    left = right;
                }
            }
        }
        out
    }
}

/// The borders a resize moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Edges {
    pub(crate) left: bool,
    pub(crate) right: bool,
    pub(crate) top: bool,
    pub(crate) bottom: bool,
}

impl Edges {
    pub(crate) fn any(self) -> bool {
        self != Edges::default()
    }
}

/// The two parts of `area`, along its longer side.
fn halves(area: Rect, ratio: f64) -> (Rect, Rect) {
    if area.w >= area.h {
        let w = (f64::from(area.w) * ratio).round() as i32;
        (
            Rect::new(area.x, area.y, w, area.h),
            Rect::new(area.x + w, area.y, area.w - w, area.h),
        )
    } else {
        let h = (f64::from(area.h) * ratio).round() as i32;
        (
            Rect::new(area.x, area.y, area.w, h),
            Rect::new(area.x, area.y + h, area.w, area.h - h),
        )
    }
}

impl Node {
    fn collect(&self, out: &mut Vec<WinId>) {
        match self {
            Node::Leaf(win) => out.push(*win),
            Node::Split { parts, .. } => parts.iter().for_each(|part| part.collect(out)),
        }
    }

    fn has(&self, win: WinId) -> bool {
        match self {
            Node::Leaf(id) => *id == win,
            Node::Split { parts, .. } => parts.iter().any(|part| part.has(win)),
        }
    }

    fn last(&self) -> Option<WinId> {
        match self {
            Node::Leaf(win) => Some(*win),
            Node::Split { parts, .. } => parts[1].last(),
        }
    }

    fn each(&mut self, change: &impl Fn(&mut WinId)) {
        match self {
            Node::Leaf(win) => change(win),
            Node::Split { parts, .. } => parts.iter_mut().for_each(|part| part.each(change)),
        }
    }

    fn split(&mut self, near: WinId, win: WinId, after: bool) {
        match self {
            Node::Leaf(id) if *id == near => {
                let (old, new) = (Node::Leaf(near), Node::Leaf(win));
                let parts = Box::new(if after { [old, new] } else { [new, old] });
                *self = Node::Split { ratio: 0.5, parts };
            }
            Node::Leaf(_) => {}
            Node::Split { parts, .. } => {
                parts.iter_mut().for_each(|p| p.split(near, win, after));
            }
        }
    }

    fn without(self, win: WinId) -> Option<Node> {
        match self {
            Node::Leaf(id) => (id != win).then_some(self),
            Node::Split { ratio, parts } => {
                let [a, b] = *parts;
                match (a.without(win), b.without(win)) {
                    (Some(a), Some(b)) => Some(Node::Split {
                        ratio,
                        parts: Box::new([a, b]),
                    }),
                    (a, b) => a.or(b),
                }
            }
        }
    }

    fn place(&self, area: Rect, out: &mut Vec<(WinId, Rect)>) {
        match self {
            Node::Leaf(win) => out.push((*win, area)),
            Node::Split { ratio, parts } => {
                let (a, b) = halves(area, *ratio);
                parts[0].place(a, out);
                parts[1].place(b, out);
            }
        }
    }

    /// Changes the split nearest to `win` on each axis whose border the drag holds. Returns which
    /// axes are done.
    fn resize(&mut self, win: WinId, area: Rect, edges: Edges, dx: f64, dy: f64) -> (bool, bool) {
        let Node::Split { ratio, parts } = self else {
            return (false, false);
        };
        let (a, b) = halves(area, *ratio);
        let first = parts[0].has(win);
        if !first && !parts[1].has(win) {
            return (true, true);
        }
        let mut done = if first {
            parts[0].resize(win, a, edges, dx, dy)
        } else {
            parts[1].resize(win, b, edges, dx, dy)
        };
        let wide = area.w >= area.h;
        let holds = match (wide, first) {
            (true, true) => edges.right,
            (true, false) => edges.left,
            (false, true) => edges.bottom,
            (false, false) => edges.top,
        };
        let axis = if wide { &mut done.0 } else { &mut done.1 };
        if holds && !*axis {
            let (by, size) = if wide { (dx, area.w) } else { (dy, area.h) };
            *ratio = (*ratio + by / f64::from(size.max(1))).clamp(0.1, 0.9);
            *axis = true;
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0,
        y: 0,
        w: 1000,
        h: 600,
    };

    fn filled(scrolling: bool, count: u64) -> Tiling {
        let mut tiling = Tiling::new(scrolling);
        for win in 1..=count {
            tiling.insert(win, win.checked_sub(1), true, 0.5);
        }
        tiling
    }

    #[test]
    fn dwindle_halves_the_last_window() {
        let mut tiling = filled(false, 3);
        assert_eq!(
            tiling.place(AREA, None),
            [
                (1, Rect::new(0, 0, 500, 600)),
                (2, Rect::new(500, 0, 500, 300)),
                (3, Rect::new(500, 300, 500, 300)),
            ]
        );
        tiling.remove(1);
        assert_eq!(tiling.place(AREA, None)[0].1, Rect::new(0, 0, 500, 600));
        tiling.remove(2);
        tiling.remove(3);
        assert_eq!(tiling, Tiling::new(false));
    }

    #[test]
    fn a_drag_moves_the_border_it_holds() {
        let mut tiling = filled(false, 3);
        let right = Edges {
            right: true,
            ..Edges::default()
        };
        tiling.resize(1, AREA, right, 100., 0.);
        assert_eq!(tiling.place(AREA, None)[0].1.w, 600);
        // The outer border of the monitor doesn't move.
        tiling.resize(3, AREA, right, 100., 0.);
        assert_eq!(tiling.place(AREA, None)[0].1.w, 600);
        let up = Edges {
            top: true,
            ..Edges::default()
        };
        tiling.resize(3, AREA, up, 0., -60.);
        assert_eq!(tiling.place(AREA, None)[2].1.h, 360);
    }

    #[test]
    fn the_strip_follows_the_focus() {
        let mut tiling = filled(true, 4);
        let at = |tiling: &mut Tiling, focus| {
            let placed = tiling.place(AREA, Some(focus));
            placed.iter().map(|(_, r)| r.x).collect::<Vec<_>>()
        };
        assert_eq!(at(&mut tiling, 1), [0, 500, 1000, 1500]);
        assert_eq!(at(&mut tiling, 3), [-500, 0, 500, 1000]);
        // In view already, so it stays.
        assert_eq!(at(&mut tiling, 2), [-500, 0, 500, 1000]);
        assert_eq!(tiling.beside(2, Dir::Right), Some(3));
        assert_eq!(tiling.beside(1, Dir::Left), None);
    }

    #[test]
    fn columns_take_messages() {
        let mut tiling = filled(true, 2);
        tiling
            .message(Some(1), "colresize 0.7500")
            .expect("a width");
        let Tiling::Scrolling { columns, .. } = &tiling else {
            panic!("scrolling");
        };
        assert_eq!(columns[0].width, 0.75);
        tiling.message(Some(1), "swapcol r").expect("a swap");
        assert_eq!(tiling.windows(), [2, 1]);
        tiling.message(Some(2), "consume").expect("a window");
        let placed = tiling.place(AREA, Some(2));
        assert_eq!(placed[1].1, Rect::new(0, 300, 1000, 300));
        assert!(tiling.message(Some(1), "nonsense").is_err());
        assert!(tiling.message(Some(1), "colresize wide").is_err());
    }
}

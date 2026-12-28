//! Where the tiled windows of a workspace go. `dwindle` halves halves, `master` keeps some windows
//! large beside a stack, `scrolling` has columns on a strip, `monocle` shows one at a time, and a
//! layout of the config places them itself.

use crate::desk::{Dir, Rect, WinId};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Layout {
    #[default]
    Dwindle,
    Master,
    Scrolling,
    Monocle,
    /// One the config registered, by its name.
    Lua(String),
}

impl Layout {
    pub(crate) fn parse(name: &str) -> Layout {
        match name {
            "master" => Layout::Master,
            "scrolling" => Layout::Scrolling,
            "monocle" => Layout::Monocle,
            name => match name.strip_prefix("lua:") {
                Some(own) => Layout::Lua(own.into()),
                None => Layout::Dwindle,
            },
        }
    }

    pub(crate) fn name(&self) -> String {
        match self {
            Layout::Dwindle => "dwindle".into(),
            Layout::Master => "master".into(),
            Layout::Scrolling => "scrolling".into(),
            Layout::Monocle => "monocle".into(),
            Layout::Lua(name) => format!("lua:{name}"),
        }
    }
}

/// The side the master windows are on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Side {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl Side {
    const ALL: [Side; 5] = [
        Side::Left,
        Side::Top,
        Side::Right,
        Side::Bottom,
        Side::Center,
    ];

    pub(crate) fn parse(name: &str) -> Option<Side> {
        match name {
            "left" => Some(Side::Left),
            "right" => Some(Side::Right),
            "top" => Some(Side::Top),
            "bottom" => Some(Side::Bottom),
            "center" => Some(Side::Center),
            _ => None,
        }
    }

    fn step(self, by: usize) -> Side {
        let at = Side::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Side::ALL[(at + by) % Side::ALL.len()]
    }
}

/// The options of the layouts, as the config has them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Options {
    /// Whether splits keep their direction when their shape changes.
    pub(crate) preserve_split: bool,
    /// Where a new window goes: 0 by the mouse, 1 to the left or top, 2 to the right or bottom.
    pub(crate) force_split: i32,
    /// The part of the first window of a new split, from 0.1 to 0.9.
    pub(crate) split_ratio: f64,
    /// How much wider than high an area has to be to be split side by side.
    pub(crate) split_width: f64,
    /// The part of the monitor the masters get.
    pub(crate) master: f64,
    /// Whether a new window becomes a master, or `None` for what the focused one is.
    pub(crate) new_master: Option<bool>,
    pub(crate) new_on_top: bool,
    pub(crate) side: Side,
    /// How many windows have to be in the stack for a centered master.
    pub(crate) center_from: usize,
    /// Of new columns, as a part of the monitor.
    pub(crate) column: f64,
    /// What `colresize +conf` steps through.
    pub(crate) widths: Vec<f64>,
    /// Whether one column has the monitor to itself.
    pub(crate) fill_alone: bool,
    /// Whether the focused column goes to the middle rather than just into view.
    pub(crate) center_focus: bool,
    pub(crate) wrap_swap: bool,
    pub(crate) wrap_focus: bool,
    /// Whether the strip goes down instead of to the right.
    pub(crate) down: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            preserve_split: false,
            force_split: 0,
            split_ratio: 0.5,
            split_width: 1.,
            master: 0.55,
            new_master: Some(false),
            new_on_top: false,
            side: Side::Left,
            center_from: 2,
            column: 0.5,
            widths: vec![0.333, 0.5, 0.667, 1.],
            fill_alone: true,
            center_focus: false,
            wrap_swap: true,
            wrap_focus: true,
            down: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Leaf(WinId),
    Split {
        /// The part of the first child.
        ratio: f64,
        /// Whether the parts are side by side. `None` goes by the shape of the area.
        beside: Option<bool>,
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
    Dwindle {
        root: Option<Node>,
        /// Where the next window goes beside the focused one, once.
        next: Option<Dir>,
    },
    Master {
        wins: Vec<WinId>,
        /// How many of them are masters.
        masters: usize,
        /// The part of the monitor for the masters, and the side, once they differ from the config.
        part: Option<f64>,
        side: Option<Side>,
    },
    Scrolling {
        columns: Vec<Column>,
        offset: f64,
    },
    Monocle(Vec<WinId>),
    Lua {
        name: String,
        wins: Vec<WinId>,
        /// What the config answered last.
        places: Vec<(WinId, Rect)>,
    },
}

fn cycle(at: usize, len: usize, forward: bool) -> usize {
    if forward {
        (at + 1) % len
    } else {
        (at + len - 1) % len
    }
}

impl Tiling {
    pub(crate) fn new(layout: &Layout) -> Tiling {
        match layout {
            Layout::Dwindle => Tiling::Dwindle {
                root: None,
                next: None,
            },
            Layout::Master => Tiling::Master {
                wins: Vec::new(),
                masters: 1,
                part: None,
                side: None,
            },
            Layout::Scrolling => Tiling::Scrolling {
                columns: Vec::new(),
                offset: 0.,
            },
            Layout::Monocle => Tiling::Monocle(Vec::new()),
            Layout::Lua(name) => Tiling::Lua {
                name: name.clone(),
                wins: Vec::new(),
                places: Vec::new(),
            },
        }
    }

    pub(crate) fn layout(&self) -> Layout {
        match self {
            Tiling::Dwindle { .. } => Layout::Dwindle,
            Tiling::Master { .. } => Layout::Master,
            Tiling::Scrolling { .. } => Layout::Scrolling,
            Tiling::Monocle(_) => Layout::Monocle,
            Tiling::Lua { name, .. } => Layout::Lua(name.clone()),
        }
    }

    /// In the order they were placed, from the left and the top.
    pub(crate) fn windows(&self) -> Vec<WinId> {
        match self {
            Tiling::Dwindle { root, .. } => {
                let mut found = Vec::new();
                if let Some(node) = root {
                    node.collect(&mut found);
                }
                found
            }
            Tiling::Scrolling { columns, .. } => {
                columns.iter().flat_map(|c| &c.wins).copied().collect()
            }
            Tiling::Master { wins, .. } | Tiling::Monocle(wins) | Tiling::Lua { wins, .. } => {
                wins.clone()
            }
        }
    }

    /// Puts `win` beside `near`, in the half of it where `after` says.
    pub(crate) fn insert(&mut self, win: WinId, near: Option<WinId>, after: bool, how: &Options) {
        match self {
            Tiling::Dwindle { root, next } => match root {
                None => *root = Some(Node::Leaf(win)),
                Some(node) => {
                    let near = near.filter(|id| node.has(*id));
                    let (mut after, mut beside) = (after, None);
                    match how.force_split {
                        1 => after = false,
                        2 => after = true,
                        _ => {}
                    }
                    if let Some(dir) = next.take() {
                        after = matches!(dir, Dir::Right | Dir::Down);
                        beside = Some(matches!(dir, Dir::Left | Dir::Right));
                    }
                    match near.or_else(|| node.last()) {
                        Some(near) => node.split(near, win, after, beside, how.split_ratio),
                        None => *node = Node::Leaf(win),
                    }
                }
            },
            Tiling::Master { wins, masters, .. } => {
                let near = near.and_then(|id| wins.iter().position(|w| *w == id));
                let master = how
                    .new_master
                    .unwrap_or_else(|| near.is_some_and(|at| at < *masters));
                if master {
                    wins.insert(0, win);
                } else if how.new_on_top {
                    wins.insert((*masters).min(wins.len()), win);
                } else {
                    wins.push(win);
                }
            }
            Tiling::Scrolling { columns, .. } => {
                let near = near.and_then(|id| columns.iter().position(|c| c.wins.contains(&id)));
                let at = near.map_or(columns.len(), |at| at + 1);
                let (width, wins) = (how.column, vec![win]);
                columns.insert(at, Column { width, wins });
            }
            Tiling::Monocle(wins) | Tiling::Lua { wins, .. } => {
                let near = near.and_then(|id| wins.iter().position(|w| *w == id));
                wins.insert(near.map_or(wins.len(), |at| at + 1), win);
            }
        }
    }

    pub(crate) fn remove(&mut self, win: WinId) {
        match self {
            Tiling::Dwindle { root, .. } => {
                *root = root.take().and_then(|node| node.without(win));
            }
            Tiling::Scrolling { columns, .. } => {
                for column in columns.iter_mut() {
                    column.wins.retain(|id| *id != win);
                }
                columns.retain(|c| !c.wins.is_empty());
            }
            Tiling::Master { wins, .. } | Tiling::Monocle(wins) | Tiling::Lua { wins, .. } => {
                wins.retain(|id| *id != win);
            }
        }
    }

    /// Calls `change` with every window, which can put another one in its place.
    fn each(&mut self, change: &impl Fn(&mut WinId)) {
        match self {
            Tiling::Dwindle { root, .. } => {
                if let Some(node) = root {
                    node.each(change);
                }
            }
            Tiling::Scrolling { columns, .. } => {
                let wins = columns.iter_mut().flat_map(|c| &mut c.wins);
                wins.for_each(change);
            }
            Tiling::Master { wins, .. } | Tiling::Monocle(wins) | Tiling::Lua { wins, .. } => {
                wins.iter_mut().for_each(change);
            }
        }
    }

    pub(crate) fn swap(&mut self, a: WinId, b: WinId) {
        self.each(&|id: &mut WinId| {
            if *id == a {
                *id = b;
            } else if *id == b {
                *id = a;
            }
        });
    }

    /// Gives the place of `old` to `new`.
    pub(crate) fn replace(&mut self, old: WinId, new: WinId) {
        self.each(&|id: &mut WinId| {
            if *id == old {
                *id = new;
            }
        });
    }

    /// Moves the border of `win` that a drag holds by a part of `area`.
    pub(crate) fn resize(
        &mut self,
        win: WinId,
        area: Rect,
        edges: Edges,
        dx: f64,
        dy: f64,
        how: &Options,
    ) {
        match self {
            Tiling::Dwindle { root, .. } => {
                if let Some(node) = root {
                    node.resize(win, area, edges, dx, dy, how.split_width);
                }
            }
            Tiling::Master {
                wins,
                masters,
                part,
                side,
            } => {
                let side = side.unwrap_or(how.side);
                let is_master = wins.iter().position(|w| *w == win) < Some(*masters);
                let by = match side {
                    Side::Left | Side::Right => dx / f64::from(area.w.max(1)),
                    Side::Top | Side::Bottom => dy / f64::from(area.h.max(1)),
                    Side::Center => 2. * dx / f64::from(area.w.max(1)),
                };
                // Which way makes the masters larger.
                let grows = match side {
                    Side::Left => edges.right || (!is_master && edges.left),
                    Side::Top => edges.bottom || (!is_master && edges.top),
                    Side::Center => edges.right == is_master,
                    Side::Right | Side::Bottom => false,
                };
                let now = part.unwrap_or(how.master);
                *part = Some((now + if grows { by } else { -by }).clamp(0.05, 0.95));
            }
            Tiling::Scrolling { columns, .. } => {
                let (by, back, size) = if how.down {
                    (dy, edges.top, area.h)
                } else {
                    (dx, edges.left, area.w)
                };
                let by = if back { -by } else { by };
                if let Some(column) = columns.iter_mut().find(|c| c.wins.contains(&win)) {
                    column.width = (column.width + by / f64::from(size.max(1))).clamp(0.1, 1.);
                }
            }
            Tiling::Monocle(_) | Tiling::Lua { .. } => {}
        }
    }

    /// The window that comes after `win` that way, where the layout has an order of its own.
    pub(crate) fn beside(&self, win: WinId, dir: Dir, how: &Options) -> Option<WinId> {
        let columns = match self {
            Tiling::Monocle(wins) => {
                let at = wins.iter().position(|id| *id == win)?;
                let forward = matches!(dir, Dir::Right | Dir::Down);
                let next = wins[cycle(at, wins.len(), forward)];
                return (next != win).then_some(next);
            }
            Tiling::Scrolling { columns, .. } => columns,
            _ => return None,
        };
        let dir = if how.down { dir.turned() } else { dir };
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
    pub(crate) fn shift(&mut self, win: WinId, dir: Dir, how: &Options) -> bool {
        let Tiling::Scrolling { columns, .. } = self else {
            return false;
        };
        let dir = if how.down { dir.turned() } else { dir };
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

    /// Does what a message says, as Hyprland names them, and returns the window that should get the
    /// focus if that changes.
    pub(crate) fn message(
        &mut self,
        win: Option<WinId>,
        message: &str,
        how: &Options,
    ) -> Result<Option<WinId>, String> {
        let (name, argument) = message.split_once(' ').unwrap_or((message, ""));
        let argument = argument.trim();
        let unknown = || Err(format!("the layout has no message `{name}`"));
        match self {
            Tiling::Dwindle { root, next } => {
                let split = root
                    .as_mut()
                    .zip(win)
                    .and_then(|(node, win)| node.parent(win));
                match (name, split) {
                    ("preselect", _) => *next = Dir::parse(argument),
                    ("togglesplit", Some(Node::Split { beside, .. })) => {
                        // Without a direction of its own it is the shape that is overruled.
                        *beside = Some(!beside.unwrap_or(true));
                    }
                    ("swapsplit", Some(Node::Split { parts, .. })) => parts.swap(0, 1),
                    ("splitratio", Some(Node::Split { ratio, .. })) => {
                        *ratio = part(*ratio * 2., argument)?.clamp(0.1, 1.9) / 2.;
                    }
                    ("movetoroot", _) => {
                        if let (Some(node), Some(win)) = (root.take(), win) {
                            *root = Some(node.into_root(win));
                        }
                    }
                    ("togglesplit" | "swapsplit" | "splitratio", _) => {}
                    _ => return unknown(),
                }
                Ok(None)
            }
            Tiling::Master {
                wins,
                masters,
                part: size,
                side,
            } => {
                let at = win.and_then(|win| wins.iter().position(|w| *w == win));
                let now = side.unwrap_or(how.side);
                match (name, at) {
                    ("swapwithmaster", Some(at)) if wins.len() > 1 => {
                        let other = if at == 0 { 1 } else { 0 };
                        wins.swap(at, other);
                        return Ok(match argument {
                            "child" => wins.get(at.max(1)).copied(),
                            "auto" | "" => None,
                            _ => wins.first().copied(),
                        });
                    }
                    ("focusmaster", Some(at)) => {
                        let to = if at == 0 && argument != "master" {
                            1
                        } else {
                            0
                        };
                        return Ok(wins.get(to).copied());
                    }
                    ("cyclenext", Some(at)) => {
                        return Ok(Some(wins[cycle(at, wins.len(), true)]));
                    }
                    ("cycleprev", Some(at)) => {
                        return Ok(Some(wins[cycle(at, wins.len(), false)]));
                    }
                    ("swapnext", Some(at)) => {
                        let to = cycle(at, wins.len(), true);
                        wins.swap(at, to);
                    }
                    ("swapprev", Some(at)) => {
                        let to = cycle(at, wins.len(), false);
                        wins.swap(at, to);
                    }
                    ("rollnext", _) if !wins.is_empty() => {
                        wins.rotate_left(1);
                        return Ok(wins.first().copied());
                    }
                    ("rollprev", _) if !wins.is_empty() => {
                        wins.rotate_right(1);
                        return Ok(wins.first().copied());
                    }
                    ("addmaster", _) => *masters = (*masters + 1).min(wins.len().max(1)),
                    ("removemaster", _) => *masters = (*masters - 1).max(1),
                    ("mfact", _) => {
                        *size = Some(part(size.unwrap_or(how.master), argument)?.clamp(0.05, 0.95));
                    }
                    ("orientationnext", _) => *side = Some(now.step(1)),
                    ("orientationprev", _) => *side = Some(now.step(Side::ALL.len() - 1)),
                    ("orientationcycle", _) => {
                        let given: Vec<Side> = argument
                            .split_whitespace()
                            .filter_map(Side::parse)
                            .collect();
                        let all = if given.is_empty() {
                            &Side::ALL[..]
                        } else {
                            &given[..]
                        };
                        let at = all.iter().position(|s| *s == now);
                        *side = Some(all[at.map_or(0, |at| (at + 1) % all.len())]);
                    }
                    (
                        "swapwithmaster" | "focusmaster" | "cyclenext" | "cycleprev" | "swapnext"
                        | "swapprev" | "rollnext" | "rollprev",
                        _,
                    ) => {}
                    _ => match name.strip_prefix("orientation").and_then(Side::parse) {
                        Some(to) => *side = Some(to),
                        None => return unknown(),
                    },
                }
                Ok(None)
            }
            Tiling::Monocle(wins) => {
                let at = win.and_then(|win| wins.iter().position(|w| *w == win));
                match (name, at) {
                    ("cyclenext", Some(at)) => Ok(Some(wins[cycle(at, wins.len(), true)])),
                    ("cycleprev", Some(at)) => Ok(Some(wins[cycle(at, wins.len(), false)])),
                    ("cyclenext" | "cycleprev", None) => Ok(None),
                    _ => unknown(),
                }
            }
            Tiling::Lua { .. } => Ok(None),
            Tiling::Scrolling { columns, offset } => {
                scroll(columns, offset, win, name, argument, how)
            }
        }
    }

    /// The part of `area` each window gets, before gaps. In the scrolling layout the strip moves so
    /// that `focus` is in view.
    pub(crate) fn place(
        &mut self,
        area: Rect,
        focus: Option<WinId>,
        how: &Options,
    ) -> Vec<(WinId, Rect)> {
        let mut out = Vec::new();
        match self {
            Tiling::Dwindle { root, .. } => {
                if let Some(node) = root {
                    if how.preserve_split {
                        node.settle(area, how.split_width);
                    }
                    node.place(area, how.split_width, &mut out);
                }
            }
            Tiling::Master {
                wins,
                masters,
                part,
                side,
            } => {
                let side = side.unwrap_or(how.side);
                place_master(
                    wins,
                    *masters,
                    part.unwrap_or(how.master),
                    side,
                    area,
                    how,
                    &mut out,
                );
            }
            Tiling::Monocle(wins) => out.extend(wins.iter().map(|win| (*win, area))),
            Tiling::Lua { wins, places, .. } => {
                let given = |win: &WinId| places.iter().find(|(id, _)| id == win).map(|(_, r)| *r);
                out.extend(wins.iter().map(|win| (*win, given(win).unwrap_or(area))));
            }
            Tiling::Scrolling { columns, offset } if how.down => {
                // The same strip, turned: x and y change places.
                let turned = Rect::new(area.y, area.x, area.h, area.w);
                place_strip(columns, offset, turned, focus, how, &mut out);
                for (_, r) in &mut out {
                    *r = Rect::new(r.y, r.x, r.h, r.w);
                }
            }
            Tiling::Scrolling { columns, offset } => {
                place_strip(columns, offset, area, focus, how, &mut out);
            }
        }
        out
    }
}

/// `now` changed by `+0.1`, or `exact 0.5` or `0.5` itself.
fn part(now: f64, text: &str) -> Result<f64, String> {
    let (exact, text) = match text.strip_prefix("exact") {
        Some(rest) => (true, rest.trim()),
        None => (false, text),
    };
    let number: f64 = text.parse().map_err(|_| format!("`{text}` is no number"))?;
    let relative = !exact && text.starts_with(['+', '-']);
    Ok(if relative { now + number } else { number })
}

fn scroll(
    columns: &mut Vec<Column>,
    offset: &mut f64,
    win: Option<WinId>,
    name: &str,
    argument: &str,
    how: &Options,
) -> Result<Option<WinId>, String> {
    let at = win.and_then(|win| columns.iter().position(|c| c.wins.contains(&win)));
    match (name, at) {
        ("colresize", _) if argument.starts_with("all ") => {
            let width = part(0., argument[4..].trim())?;
            columns
                .iter_mut()
                .for_each(|c| c.width = width.clamp(0.1, 1.));
        }
        ("colresize", Some(at)) => {
            let (width, widths) = (columns[at].width, &how.widths);
            let first = widths.first().copied().unwrap_or(width);
            let last = widths.last().copied().unwrap_or(width);
            columns[at].width = match argument {
                "+conf" => {
                    let wider = widths.iter().copied().find(|w| *w > width + 0.01);
                    wider.unwrap_or(first)
                }
                "-conf" => {
                    let narrower = widths.iter().rev().copied().find(|w| *w < width - 0.01);
                    narrower.unwrap_or(last)
                }
                text => part(width, text)?,
            }
            .clamp(0.1, 1.);
        }
        ("swapcol", Some(at)) => {
            let forward = !argument.starts_with('l');
            let to = cycle(at, columns.len(), forward);
            let wraps = (to > at) != forward;
            if !wraps || how.wrap_swap {
                columns.swap(at, to);
            }
        }
        ("movecoltoworkspace", _) => {}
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
        // The focused window joins the column that way, or leaves the one it shares.
        ("consume_or_expel", Some(at)) => {
            let Some(win) = win else { return Ok(None) };
            let back = argument.starts_with(['l', 'p']);
            if columns[at].wins.len() > 1 {
                let width = columns[at].width;
                columns[at].wins.retain(|id| *id != win);
                let wins = vec![win];
                columns.insert(if back { at } else { at + 1 }, Column { width, wins });
            } else {
                let to = if back {
                    at.checked_sub(1)
                } else {
                    Some(at + 1)
                };
                if let Some(to) = to.filter(|to| *to < columns.len()) {
                    columns[to].wins.push(win);
                    columns.remove(at);
                }
            }
        }
        ("move", at) => {
            let step = argument.trim_start_matches('+');
            if let Some(count) = step.strip_suffix("col").or(argument.strip_suffix("col")) {
                let by: i64 = count
                    .trim()
                    .parse()
                    .map_err(|_| format!("`{argument}` is no number of columns"))?;
                let to = at.map(|at| (at as i64 + by).clamp(0, columns.len() as i64 - 1));
                let to = to.and_then(|to| columns.get(to as usize));
                return Ok(to.and_then(|c| c.wins.first().copied()));
            }
            *offset = part(*offset, argument)?;
        }
        ("focus", Some(at)) => {
            let forward = !argument.starts_with(['l', 'u', 't']);
            if argument.starts_with(['u', 't', 'd', 'b']) {
                let wins = &columns[at].wins;
                let row = wins.iter().position(|id| Some(*id) == win).unwrap_or(0);
                return Ok(Some(wins[cycle(row, wins.len(), forward)]));
            }
            let to = cycle(at, columns.len(), forward);
            let wraps = (to > at) != forward;
            if !wraps || how.wrap_focus {
                return Ok(columns[to].wins.first().copied());
            }
        }
        ("fit", at) => {
            let (from, to) = match (argument, at) {
                ("active", Some(at)) => (at, at + 1),
                ("tobeg", Some(at)) => (0, at + 1),
                ("toend", Some(at)) => (at, columns.len()),
                _ => (0, columns.len()),
            };
            let width = 1. / to.saturating_sub(from).max(1) as f64;
            columns[from..to]
                .iter_mut()
                .for_each(|c| c.width = width.max(0.1));
        }
        (
            "promote" | "consume" | "expel" | "consume_or_expel" | "colresize" | "swapcol"
            | "focus",
            _,
        ) => {}
        _ => return Err(format!("the layout has no message `{name}`")),
    }
    Ok(None)
}

fn place_strip(
    columns: &[Column],
    offset: &mut f64,
    area: Rect,
    focus: Option<WinId>,
    how: &Options,
    out: &mut Vec<(WinId, Rect)>,
) {
    let full = f64::from(area.w);
    let alone = columns.len() == 1 && how.fill_alone;
    let width = |c: &Column| (if alone { 1. } else { c.width }) * full;
    let total: f64 = columns.iter().map(width).sum();
    if total <= full {
        *offset = (total - full) / 2.;
    } else {
        let mut left = 0.;
        for column in columns {
            let width = width(column);
            if focus.is_some_and(|win| column.wins.contains(&win)) {
                *offset = if how.center_focus {
                    left + (width - full) / 2.
                } else {
                    offset.clamp((left + width - full).min(left), left)
                };
            }
            left += width;
        }
        if !how.center_focus {
            *offset = offset.clamp(0., total - full);
        }
    }
    let mut left = -*offset;
    for column in columns {
        let right = left + width(column);
        let (x0, x1) = (left.round() as i32, right.round() as i32);
        stack(
            &column.wins,
            Rect::new(area.x + x0, area.y, x1 - x0, area.h),
            true,
            out,
        );
        left = right;
    }
}

/// Shares `area` out evenly, one below the other or side by side.
fn stack(wins: &[WinId], area: Rect, down: bool, out: &mut Vec<(WinId, Rect)>) {
    let count = wins.len() as i32;
    for (i, win) in (0i32..).zip(wins) {
        let part = |size: i32| (size * i / count, size * (i + 1) / count);
        let rect = if down {
            let (y0, y1) = part(area.h);
            Rect::new(area.x, area.y + y0, area.w, y1 - y0)
        } else {
            let (x0, x1) = part(area.w);
            Rect::new(area.x + x0, area.y, x1 - x0, area.h)
        };
        out.push((*win, rect));
    }
}

fn place_master(
    wins: &[WinId],
    masters: usize,
    part: f64,
    side: Side,
    area: Rect,
    how: &Options,
    out: &mut Vec<(WinId, Rect)>,
) {
    let (masters, rest) = wins.split_at(masters.min(wins.len()));
    let side = match side {
        Side::Center if rest.len() < how.center_from => Side::Left,
        side => side,
    };
    let wide = matches!(side, Side::Top | Side::Bottom);
    if rest.is_empty() {
        stack(masters, area, !wide, out);
        return;
    }
    if side == Side::Center {
        let w = (f64::from(area.w) * part).round() as i32;
        let left = (area.w - w) / 2;
        stack(
            masters,
            Rect::new(area.x + left, area.y, w, area.h),
            true,
            out,
        );
        let on_right: Vec<WinId> = rest.iter().copied().step_by(2).collect();
        let on_left: Vec<WinId> = rest.iter().copied().skip(1).step_by(2).collect();
        let right = area.x + left + w;
        stack(
            &on_right,
            Rect::new(right, area.y, area.right() - right, area.h),
            true,
            out,
        );
        stack(&on_left, Rect::new(area.x, area.y, left, area.h), true, out);
        return;
    }
    let first = matches!(side, Side::Left | Side::Top);
    let (a, b) = halves(area, if first { part } else { 1. - part }, !wide);
    let (large, small) = if first { (a, b) } else { (b, a) };
    stack(masters, large, !wide, out);
    stack(rest, small, !wide, out);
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

/// The two parts of `area`, side by side or one above the other.
fn halves(area: Rect, ratio: f64, beside: bool) -> (Rect, Rect) {
    if beside {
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

fn is_wide(area: Rect, by: f64) -> bool {
    f64::from(area.w) >= f64::from(area.h) * by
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

    /// The split that `win` is directly in.
    fn parent(&mut self, win: WinId) -> Option<&mut Node> {
        let Node::Split { parts, .. } = self else {
            return None;
        };
        if parts.contains(&Node::Leaf(win)) {
            return Some(self);
        }
        let Node::Split { parts, .. } = self else {
            return None;
        };
        parts.iter_mut().find_map(|part| part.parent(win))
    }

    fn each(&mut self, change: &impl Fn(&mut WinId)) {
        match self {
            Node::Leaf(win) => change(win),
            Node::Split { parts, .. } => parts.iter_mut().for_each(|part| part.each(change)),
        }
    }

    fn split(&mut self, near: WinId, win: WinId, after: bool, beside: Option<bool>, ratio: f64) {
        match self {
            Node::Leaf(id) if *id == near => {
                let (old, new) = (Node::Leaf(near), Node::Leaf(win));
                let parts = Box::new(if after { [old, new] } else { [new, old] });
                *self = Node::Split {
                    ratio,
                    beside,
                    parts,
                };
            }
            Node::Leaf(_) => {}
            Node::Split { parts, .. } => parts
                .iter_mut()
                .for_each(|p| p.split(near, win, after, beside, ratio)),
        }
    }

    fn without(self, win: WinId) -> Option<Node> {
        match self {
            Node::Leaf(id) => (id != win).then_some(self),
            Node::Split {
                ratio,
                beside,
                parts,
            } => {
                let [a, b] = *parts;
                match (a.without(win), b.without(win)) {
                    (Some(a), Some(b)) => Some(Node::Split {
                        ratio,
                        beside,
                        parts: Box::new([a, b]),
                    }),
                    (a, b) => a.or(b),
                }
            }
        }
    }

    /// Gives `win` one half of everything.
    fn into_root(self, win: WinId) -> Node {
        if !self.has(win) {
            return self;
        }
        match self.without(win) {
            Some(rest) => Node::Split {
                ratio: 0.5,
                beside: None,
                parts: Box::new([Node::Leaf(win), rest]),
            },
            None => Node::Leaf(win),
        }
    }

    /// Fixes the direction of splits that have none.
    fn settle(&mut self, area: Rect, by: f64) {
        if let Node::Split {
            ratio,
            beside,
            parts,
        } = self
        {
            let beside = *beside.get_or_insert(is_wide(area, by));
            let (a, b) = halves(area, *ratio, beside);
            parts[0].settle(a, by);
            parts[1].settle(b, by);
        }
    }

    fn place(&self, area: Rect, by: f64, out: &mut Vec<(WinId, Rect)>) {
        match self {
            Node::Leaf(win) => out.push((*win, area)),
            Node::Split {
                ratio,
                beside,
                parts,
            } => {
                let (a, b) = halves(area, *ratio, beside.unwrap_or(is_wide(area, by)));
                parts[0].place(a, by, out);
                parts[1].place(b, by, out);
            }
        }
    }

    /// Changes the split nearest to `win` on each axis whose border the drag holds. Returns which
    /// axes are done.
    fn resize(
        &mut self,
        win: WinId,
        area: Rect,
        edges: Edges,
        dx: f64,
        dy: f64,
        by: f64,
    ) -> (bool, bool) {
        let Node::Split {
            ratio,
            beside,
            parts,
        } = self
        else {
            return (false, false);
        };
        let wide = beside.unwrap_or(is_wide(area, by));
        let (a, b) = halves(area, *ratio, wide);
        let first = parts[0].has(win);
        if !first && !parts[1].has(win) {
            return (true, true);
        }
        let mut done = if first {
            parts[0].resize(win, a, edges, dx, dy, by)
        } else {
            parts[1].resize(win, b, edges, dx, dy, by)
        };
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

    fn filled(layout: Layout, count: u64) -> Tiling {
        let mut tiling = Tiling::new(&layout);
        for win in 1..=count {
            tiling.insert(win, win.checked_sub(1), true, &Options::default());
        }
        tiling
    }

    fn place(tiling: &mut Tiling, focus: Option<WinId>) -> Vec<(WinId, Rect)> {
        tiling.place(AREA, focus, &Options::default())
    }

    fn say(tiling: &mut Tiling, win: WinId, message: &str) -> Option<WinId> {
        let answer = tiling.message(Some(win), message, &Options::default());
        answer.expect("a message the layout has")
    }

    #[test]
    fn dwindle_halves_the_last_window() {
        let mut tiling = filled(Layout::Dwindle, 3);
        assert_eq!(
            place(&mut tiling, None),
            [
                (1, Rect::new(0, 0, 500, 600)),
                (2, Rect::new(500, 0, 500, 300)),
                (3, Rect::new(500, 300, 500, 300)),
            ]
        );
        tiling.remove(1);
        assert_eq!(place(&mut tiling, None)[0].1, Rect::new(0, 0, 500, 600));
        tiling.remove(2);
        tiling.remove(3);
        assert_eq!(tiling, Tiling::new(&Layout::Dwindle));
    }

    #[test]
    fn dwindle_takes_messages() {
        let mut tiling = filled(Layout::Dwindle, 2);
        say(&mut tiling, 1, "togglesplit");
        assert_eq!(place(&mut tiling, None)[0].1, Rect::new(0, 0, 1000, 300));
        say(&mut tiling, 1, "swapsplit");
        assert_eq!(tiling.windows(), [2, 1]);
        say(&mut tiling, 1, "splitratio +0.5");
        assert_eq!(place(&mut tiling, None)[0].1.h, 450);
        say(&mut tiling, 1, "preselect l");
        tiling.insert(3, Some(1), true, &Options::default());
        let placed = place(&mut tiling, None);
        assert_eq!(placed[1], (3, Rect::new(0, 450, 500, 150)));
        say(&mut tiling, 1, "movetoroot");
        assert_eq!(place(&mut tiling, None)[0], (1, Rect::new(0, 0, 500, 600)));
    }

    #[test]
    fn a_kept_split_stays_when_its_shape_changes() {
        let mut tiling = filled(Layout::Dwindle, 2);
        let how = Options {
            preserve_split: true,
            ..Options::default()
        };
        tiling.place(AREA, None, &how);
        let high = Rect::new(0, 0, 400, 900);
        assert_eq!(tiling.place(high, None, &how)[0].1.w, 200);
    }

    #[test]
    fn a_drag_moves_the_border_it_holds() {
        let mut tiling = filled(Layout::Dwindle, 3);
        let how = Options::default();
        let right = Edges {
            right: true,
            ..Edges::default()
        };
        tiling.resize(1, AREA, right, 100., 0., &how);
        assert_eq!(place(&mut tiling, None)[0].1.w, 600);
        // The outer border of the monitor doesn't move.
        tiling.resize(3, AREA, right, 100., 0., &how);
        assert_eq!(place(&mut tiling, None)[0].1.w, 600);
        let up = Edges {
            top: true,
            ..Edges::default()
        };
        tiling.resize(3, AREA, up, 0., -60., &how);
        assert_eq!(place(&mut tiling, None)[2].1.h, 360);
        let mut master = filled(Layout::Master, 2);
        master.resize(1, AREA, right, 100., 0., &how);
        assert_eq!(place(&mut master, None)[0].1.w, 650);
    }

    #[test]
    fn masters_are_large_beside_a_stack() {
        let mut tiling = filled(Layout::Master, 3);
        assert_eq!(
            place(&mut tiling, None),
            [
                (1, Rect::new(0, 0, 550, 600)),
                (2, Rect::new(550, 0, 450, 300)),
                (3, Rect::new(550, 300, 450, 300)),
            ]
        );
        say(&mut tiling, 3, "swapwithmaster");
        assert_eq!(tiling.windows(), [3, 2, 1]);
        say(&mut tiling, 3, "mfact exact 0.5");
        say(&mut tiling, 3, "orientationtop");
        assert_eq!(place(&mut tiling, None)[0].1, Rect::new(0, 0, 1000, 300));
        say(&mut tiling, 3, "orientationcenter");
        let placed = place(&mut tiling, None);
        assert_eq!(placed[0].1, Rect::new(250, 0, 500, 600));
        assert_eq!(placed[1].1, Rect::new(750, 0, 250, 600));
        assert_eq!(placed[2].1, Rect::new(0, 0, 250, 600));
        say(&mut tiling, 3, "addmaster");
        assert_eq!(place(&mut tiling, None)[1].1.h, 300);
        assert_eq!(say(&mut tiling, 3, "cyclenext"), Some(2));
    }

    #[test]
    fn monocle_shows_one_at_a_time() {
        let mut tiling = filled(Layout::Monocle, 3);
        assert!(place(&mut tiling, None).iter().all(|(_, r)| *r == AREA));
        assert_eq!(say(&mut tiling, 3, "cyclenext"), Some(1));
        let beside = |win, dir| tiling.beside(win, dir, &Options::default());
        assert_eq!(beside(1, Dir::Left), Some(3));
    }

    #[test]
    fn the_strip_follows_the_focus() {
        let mut tiling = filled(Layout::Scrolling, 4);
        let at = |tiling: &mut Tiling, focus| {
            let placed = place(tiling, Some(focus));
            placed.iter().map(|(_, r)| r.x).collect::<Vec<_>>()
        };
        assert_eq!(at(&mut tiling, 1), [0, 500, 1000, 1500]);
        assert_eq!(at(&mut tiling, 3), [-500, 0, 500, 1000]);
        // In view already, so it stays.
        assert_eq!(at(&mut tiling, 2), [-500, 0, 500, 1000]);
        let how = Options::default();
        assert_eq!(tiling.beside(2, Dir::Right, &how), Some(3));
        assert_eq!(tiling.beside(1, Dir::Left, &how), None);
        let down = Options {
            down: true,
            ..Options::default()
        };
        assert_eq!(tiling.beside(2, Dir::Down, &down), Some(3));
        let placed = tiling.place(AREA, Some(1), &down);
        assert_eq!(placed[1].1, Rect::new(0, 300, 1000, 300));
    }

    #[test]
    fn columns_take_messages() {
        let mut tiling = filled(Layout::Scrolling, 2);
        say(&mut tiling, 1, "colresize 0.7500");
        let Tiling::Scrolling { columns, .. } = &tiling else {
            panic!("scrolling");
        };
        assert_eq!(columns[0].width, 0.75);
        assert_eq!(say(&mut tiling, 1, "move +1col"), Some(2));
        say(&mut tiling, 1, "swapcol r");
        assert_eq!(tiling.windows(), [2, 1]);
        say(&mut tiling, 2, "consume");
        let placed = place(&mut tiling, Some(2));
        assert_eq!(placed[1].1, Rect::new(0, 300, 1000, 300));
        say(&mut tiling, 1, "consume_or_expel prev");
        assert_eq!(tiling.windows(), [1, 2]);
        let how = Options::default();
        assert!(tiling.message(Some(1), "nonsense", &how).is_err());
        assert!(tiling.message(Some(1), "colresize wide", &how).is_err());
    }
}

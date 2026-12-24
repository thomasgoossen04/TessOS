//! Splitting a rectangle into rows or columns.

use crate::Rect;

/// The length a part of a [`Layout`] asks for, along the direction of the split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Constraint {
    /// Exactly this many cells.
    Length(u16),
    /// This share of the whole, from 0 to 100.
    Percentage(u16),
    /// Up to this many cells.
    Max(u16),
    /// At least this many cells; grows when there is no `Fill`.
    Min(u16),
    /// The cells that are left, shared by weight.
    Fill(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Columns, left to right.
    Horizontal,
    /// Rows, top to bottom.
    Vertical,
}

/// A split of a rectangle into consecutive parts.
#[derive(Debug, Clone)]
pub struct Layout {
    pub direction: Direction,
    pub constraints: Vec<Constraint>,
    /// Empty cells between parts.
    pub spacing: u16,
}

impl Layout {
    pub fn vertical(constraints: impl Into<Vec<Constraint>>) -> Layout {
        Layout {
            direction: Direction::Vertical,
            constraints: constraints.into(),
            spacing: 0,
        }
    }

    pub fn horizontal(constraints: impl Into<Vec<Constraint>>) -> Layout {
        Layout {
            direction: Direction::Horizontal,
            constraints: constraints.into(),
            spacing: 0,
        }
    }

    pub fn spacing(mut self, cells: u16) -> Layout {
        self.spacing = cells;
        self
    }

    /// One rectangle per constraint, in order. When they don't fit, `Percentage` parts shrink
    /// first, then `Length`, `Max` and `Min`, each from the last one backwards.
    pub fn split(&self, area: Rect) -> Vec<Rect> {
        let total = match self.direction {
            Direction::Horizontal => area.width,
            Direction::Vertical => area.height,
        };
        let gaps = u32::from(self.spacing) * self.constraints.len().saturating_sub(1) as u32;
        let sizes = solve(&self.constraints, u32::from(total).saturating_sub(gaps));
        let mut offset = 0u32;
        sizes
            .into_iter()
            .map(|size| {
                let start = offset.min(u32::from(total)) as u16;
                let size = (size as u16).min(total - start);
                offset += u32::from(size) + u32::from(self.spacing);
                match self.direction {
                    Direction::Horizontal => {
                        Rect::new(area.x.saturating_add(start), area.y, size, area.height)
                    }
                    Direction::Vertical => {
                        Rect::new(area.x, area.y.saturating_add(start), area.width, size)
                    }
                }
            })
            .collect()
    }

    /// [`split`](Layout::split) into an array, to destructure in one line.
    ///
    /// Panics if `N` isn't the number of constraints.
    pub fn areas<const N: usize>(&self, area: Rect) -> [Rect; N] {
        assert_eq!(N, self.constraints.len(), "one area per constraint");
        let mut areas = [Rect::default(); N];
        areas.copy_from_slice(&self.split(area));
        areas
    }
}

fn solve(constraints: &[Constraint], total: u32) -> Vec<u32> {
    use Constraint::{Fill, Length, Max, Min, Percentage};
    let mut sizes: Vec<u32> = constraints
        .iter()
        .map(|constraint| match *constraint {
            Length(n) | Max(n) | Min(n) => u32::from(n),
            Percentage(p) => total * u32::from(p.min(100)) / 100,
            Fill(_) => 0,
        })
        .collect();
    let mut over = sizes.iter().sum::<u32>().saturating_sub(total);
    let order: [fn(&Constraint) -> bool; 4] = [
        |c| matches!(c, Percentage(_)),
        |c| matches!(c, Length(_)),
        |c| matches!(c, Max(_)),
        |c| matches!(c, Min(_)),
    ];
    for shrinks in order {
        for (size, constraint) in sizes.iter_mut().zip(constraints).rev() {
            if shrinks(constraint) {
                let cut = over.min(*size);
                *size -= cut;
                over -= cut;
            }
        }
    }

    let left = total.saturating_sub(sizes.iter().sum());
    let has_fill = constraints.iter().any(|c| matches!(c, Fill(w) if *w > 0));
    let weight = |c: &Constraint| match *c {
        Fill(w) if has_fill => u32::from(w),
        Min(_) if !has_fill => 1,
        _ => 0,
    };
    let weights: u32 = constraints.iter().map(weight).sum();
    if weights == 0 {
        return sizes;
    }
    let mut seen = 0u64;
    for (size, constraint) in sizes.iter_mut().zip(constraints) {
        let before = u64::from(left) * seen / u64::from(weights);
        seen += u64::from(weight(constraint));
        *size += (u64::from(left) * seen / u64::from(weights) - before) as u32;
    }
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;
    use Constraint::*;

    fn heights(constraints: &[Constraint], total: u16) -> Vec<u16> {
        Layout::vertical(constraints)
            .split(Rect::new(0, 0, 10, total))
            .iter()
            .map(|r| r.height)
            .collect()
    }

    #[test]
    fn fill_takes_what_is_left() {
        assert_eq!(heights(&[Length(1), Fill(1), Length(3)], 24), [1, 20, 3]);
        assert_eq!(heights(&[Fill(1), Fill(2)], 10), [3, 7]);
        assert_eq!(heights(&[Min(2), Length(3)], 10), [7, 3]);
        assert_eq!(heights(&[Percentage(50), Max(2), Fill(1)], 10), [5, 2, 3]);
    }

    #[test]
    fn parts_shrink_to_fit() {
        assert_eq!(heights(&[Length(5), Min(4), Length(5)], 8), [4, 4, 0]);
        let parts = Layout::vertical([Length(3), Length(3)])
            .spacing(1)
            .split(Rect::new(0, 0, 1, 2));
        assert!(parts.iter().all(|r| r.bottom() <= 2));
    }
}

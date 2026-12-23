//! Where the agents' columns are in a strip that is wider than the window when they don't all fit.

/// The space between two columns.
pub(crate) const GAP: f32 = 8.0;

/// The left edge and width of each column in a strip `viewport` wide. `shares` are parts of the
/// viewport. When there is room left, the last column takes it.
pub(crate) fn columns(shares: &[f32], viewport: f32) -> Vec<(f32, f32)> {
    let mut x = 0.0;
    let mut columns: Vec<(f32, f32)> = shares
        .iter()
        .map(|share| {
            let width = ((viewport + GAP) * share - GAP).max(1.0);
            let column = (x, width);
            x += width + GAP;
            column
        })
        .collect();
    if let Some((x, width)) = columns.last_mut() {
        *width = width.max(viewport - *x);
    }
    columns
}

/// How far the strip scrolls so that column `focus` is in view, moving no further than it must.
pub(crate) fn scroll(columns: &[(f32, f32)], focus: usize, viewport: f32, now: f32) -> f32 {
    let (Some(&(x, width)), Some(&(last, last_width))) = (columns.get(focus), columns.last())
    else {
        return 0.0;
    };
    let most = (last + last_width - viewport).max(0.0);
    // The left edge wins for a column wider than the viewport.
    now.max(x + width - viewport).min(x).clamp(0.0, most)
}

/// The column after `focus` in a direction, going round at the ends.
pub(crate) fn step(focus: usize, count: usize, right: bool) -> usize {
    match count {
        0 => 0,
        _ if right => (focus + 1) % count,
        _ => (focus + count - 1) % count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fill_the_strip_and_then_overflow() {
        assert_eq!(columns(&[0.5], 1000.0), [(0.0, 1000.0)]);
        let two = columns(&[0.5, 0.5], 1000.0);
        assert_eq!(two, [(0.0, 496.0), (504.0, 496.0)]);
        let three = columns(&[0.5, 0.5, 0.5], 1000.0);
        assert_eq!(three[2], (1008.0, 496.0));
        let (x, width) = columns(&[0.3, 0.5], 1000.0)[1];
        assert_eq!(x + width, 1000.0);
    }

    #[test]
    fn the_strip_moves_only_when_the_column_is_out_of_view() {
        let three = columns(&[0.5, 0.5, 0.5], 1000.0);
        assert_eq!(scroll(&three, 1, 1000.0, 0.0), 0.0);
        assert_eq!(scroll(&three, 2, 1000.0, 0.0), 504.0);
        assert_eq!(scroll(&three, 1, 1000.0, 504.0), 504.0);
        assert_eq!(scroll(&three, 0, 1000.0, 504.0), 0.0);
        assert_eq!(scroll(&three[..1], 0, 1000.0, 504.0), 0.0, "columns closed");
        assert_eq!(scroll(&[], 0, 1000.0, 5.0), 0.0);
    }

    #[test]
    fn focus_goes_round() {
        assert_eq!((step(2, 3, true), step(0, 3, false)), (0, 2));
        assert_eq!((step(0, 1, true), step(0, 0, false)), (0, 0));
    }
}

//! Finds the lines of a drawing: outlines, edges that stand before something, and folds.

use super::grid::Grid;
use super::{Shape, dot};

/// How much a line stands out: 1 and up for a fold or a seam, 2 for an edge, 3 for an outline.
#[derive(Debug, Default)]
pub(crate) struct Lines {
    pub level: Grid,
    pub paths: Vec<Path>,
}

#[derive(Debug, Default)]
pub(crate) struct Path {
    pub at: Vec<(u32, u32)>,
    pub level: f32,
}

/// `lettering` gets none, since lines would fill its letters.
pub(crate) fn find(shape: &Shape, lettering: &Grid<bool>) -> Lines {
    let (width, height) = (shape.width, shape.height);
    let there = |i: usize| shape.ids[i] != 0;
    let around = lettering.grown(shape.pixels(2.0).ceil() as usize);
    const FAR: f32 = 1e9;
    let depth = |i: usize| if there(i) { shape.depth[i] } else { FAR };
    let level = Grid::from(width, height, |i| {
        let (x, y) = (i % width, i / width);
        if x < 3 || y < 3 || x + 3 >= width || y + 3 >= height || around.at[i] {
            return 0.0;
        }
        if !there(i) {
            let beside = [i - 1, i + 1, i - width, i + width];
            return if beside.into_iter().any(there) {
                3.4
            } else {
                0.0
            };
        }
        let mut level: f32 = 0.0;
        let here = shape.depth[i];
        // A step counts by how large it is beside a pixel of a large picture there.
        let pixel = if shape.finest > 0.0 {
            shape.finest
        } else {
            here / (shape.focal * width as f32)
        } * shape.scale;
        for step in [1, width] {
            let (before, after) = (depth(i - step), depth(i + step));
            let jump = (before + after - 2.0 * here).abs();
            if here <= before.min(after) + 2.7 * pixel {
                if jump > 61.0 * pixel {
                    level = level.max(3.0);
                } else if jump > 6.8 * pixel {
                    level = level.max(2.0);
                }
            }
            if there(i + step) {
                let turn = 1.0 - dot(shape.normal[i], shape.normal[i + step]);
                if turn > 0.010 {
                    level = level.max(1.0 + (turn * 2.0).min(0.6));
                }
            }
            if there(i - step) && shape.ids[i] != shape.ids[i - step] {
                level = level.max(1.0);
            }
        }
        level
    });
    let thin = thinned(&Grid::from(width, height, |i| level.at[i] > 0.9));
    let paths = trace(&thin, &level);
    Lines { level, paths }
}

/// Wears lines down to one pixel (Zhang and Suen).
fn thinned(thick: &Grid<bool>) -> Grid<bool> {
    let (width, height) = (thick.width, thick.height);
    let mut now = thick.clone();
    let mut left: Vec<usize> = (0..now.at.len())
        .filter(|i| {
            let (x, y) = (i % width, i / width);
            now.at[*i] && x > 0 && y > 0 && x + 1 < width && y + 1 < height
        })
        .collect();
    loop {
        let before = left.len();
        for second in [false, true] {
            let goes = |i: usize| {
                let ring = [
                    i - width,
                    i - width + 1,
                    i + 1,
                    i + width + 1,
                    i + width,
                    i + width - 1,
                    i - 1,
                    i - width - 1,
                ]
                .map(|i| now.at[i]);
                let count = ring.iter().filter(|v| **v).count();
                let starts = (0..8).filter(|i| !ring[*i] && ring[(i + 1) % 8]).count();
                let (up, right, down, left) = (ring[0], ring[2], ring[4], ring[6]);
                (2..=6).contains(&count)
                    && starts == 1
                    && if second {
                        !(up && right && left) && !(up && down && left)
                    } else {
                        !(up && right && down) && !(right && down && left)
                    }
            };
            let gone: Vec<usize> = left.iter().copied().filter(|i| goes(*i)).collect();
            for i in gone {
                now.at[i] = false;
            }
            left.retain(|i| now.at[*i]);
        }
        if left.len() == before {
            return now;
        }
    }
}

/// Follows the lines, first from their ends and then the loops that are left.
fn trace(thin: &Grid<bool>, level: &Grid) -> Vec<Path> {
    let (width, height) = (thin.width, thin.height);
    const AROUND: [(i32, i32); 8] = [
        (0, 1),
        (1, 0),
        (0, -1),
        (-1, 0),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];
    let inside = |x: i32, y: i32| x > 0 && y > 0 && x + 1 < width as i32 && y + 1 < height as i32;
    let at = |x: i32, y: i32| y as usize * width + x as usize;
    let mut seen = vec![false; thin.at.len()];
    let mut paths = Vec::new();
    for loops in [false, true] {
        for start in 0..thin.at.len() {
            let (mut x, mut y) = ((start % width) as i32, (start / width) as i32);
            if !thin.at[start] || seen[start] || !inside(x, y) {
                continue;
            }
            let beside = AROUND.iter().filter(|(a, b)| thin.at[at(x + b, y + a)]);
            if !loops && beside.count() != 1 {
                continue;
            }
            let mut path = Vec::new();
            let (mut along_x, mut along_y) = (0.0f32, 0.0f32);
            loop {
                seen[at(x, y)] = true;
                path.push((x as u32, y as u32));
                let next = AROUND
                    .iter()
                    .map(|(a, b)| (x + b, y + a, *a as f32, *b as f32))
                    .filter(|(x, y, ..)| inside(*x, *y) && thin.at[at(*x, *y)] && !seen[at(*x, *y)])
                    .map(|(x, y, a, b)| (x, y, (a * along_y + b * along_x) / a.hypot(b)))
                    .reduce(|best, next| if next.2 > best.2 { next } else { best });
                let Some((to_x, to_y, straight)) = next else {
                    break;
                };
                if path.len() > 6 && straight < -0.3 {
                    break;
                }
                along_y = 0.7 * along_y + 0.3 * (to_y - y) as f32;
                along_x = 0.7 * along_x + 0.3 * (to_x - x) as f32;
                (x, y) = (to_x, to_y);
            }
            let mut levels: Vec<f32> = path
                .iter()
                .map(|(x, y)| {
                    let (x, y) = (*x as usize, *y as usize);
                    let rows = y - 1..=y + 1;
                    rows.flat_map(|y| &level.at[y * width + x - 1..=y * width + x + 1])
                        .fold(0.0, |a: f32, b| a.max(*b))
                })
                .collect();
            levels.sort_unstable_by(f32::total_cmp);
            paths.push(Path {
                level: levels[levels.len() / 2],
                at: path,
            });
        }
    }
    paths
}

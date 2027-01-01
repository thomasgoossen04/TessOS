use super::*;

/// A ball with a letter-like bar on it, before a box that stands behind, lit from the upper left.
pub(crate) fn sample(width: usize, height: usize) -> Shape {
    let mut shape = Shape {
        width,
        height,
        right: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        focal: 1.4,
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        scale: Shape::scale_for(width, height),
        guides: vec![vec![[0.0, height as f32 / 2.0], [width as f32, 10.0]]],
        ..Shape::default()
    };
    let radius = height as f32 * 0.3;
    for i in 0..width * height {
        let x = (i % width) as f32 - width as f32 * 0.4;
        let y = (i / width) as f32 - height as f32 * 0.5;
        let out = (x * x + y * y) / (radius * radius);
        let (normal, depth, id) = if out < 1.0 {
            let toward = (1.0 - out).sqrt();
            let bar = y.abs() < radius * 0.12 && x.abs() < radius * 0.5;
            let normal = [x / radius, -toward, -y / radius];
            (normal, 10.0 - toward, 4 + u32::from(bar) * 5)
        } else if x > 0.0 && x < radius * 1.9 && y.abs() < radius * 0.8 {
            ([0.0, -1.0, 0.0], 14.0, 16)
        } else {
            ([0.0; 3], 0.0, 0)
        };
        let light = dot(normal, [-0.5, -0.6, 0.62]).max(0.0) * 0.8 + 0.05;
        let light = if id & LETTERING != 0 { 1.0 } else { light };
        let value = if id == 0 { 0 } else { (light * 255.0) as u8 };
        let clear = if id == 0 { 0 } else { 255 };
        shape.light.push([value, value, value, clear]);
        shape.normal.push(normal);
        shape.depth.push(depth);
        shape.ids.push(id);
    }
    shape
}

fn brightness(image: &Image, x: usize, y: usize) -> u32 {
    let at = (y * image.width() as usize + x) * 4;
    image.pixels()[at..at + 3]
        .iter()
        .map(|v| u32::from(*v))
        .sum()
}

/// The average around a point.
fn around(image: &Image, x: usize, y: usize, out: usize) -> f32 {
    let mut sum = 0;
    for y in y - out..=y + out {
        for x in x - out..=x + out {
            sum += brightness(image, x, y);
        }
    }
    sum as f32 / ((2 * out + 1) * (2 * out + 1) * 3) as f32
}

#[test]
fn every_style_draws_the_same_picture_again() {
    let shape = sample(240, 160);
    for (name, style) in Style::ALL {
        let first = draw(&shape, style, 7);
        assert!(first.pixels() == draw(&shape, style, 7).pixels(), "{name}");
        if style.needs_shape() {
            assert!(first.pixels() != draw(&shape, style, 8).pixels(), "{name}");
        }
    }
}

/// The average difference of a color.
pub(crate) fn difference(a: &Image, b: &Image) -> f32 {
    let pairs = a.pixels().iter().zip(b.pixels());
    let sum: u64 = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    sum as f32 / a.pixels().len() as f32
}

#[test]
fn a_hair_of_difference_in_the_light_leaves_the_drawing_as_it_is() {
    let shape = sample(480, 320);
    let mut other = shape.clone();
    for pixel in other.light.iter_mut().step_by(997) {
        pixel[0] = pixel[0].saturating_add(2);
    }
    for style in [Style::Ink, Style::Pencil, Style::Wash] {
        let (first, near) = (draw(&shape, style, 1), draw(&other, style, 1));
        let another = draw(&shape, style, 2);
        let (near, far) = (difference(&first, &near), difference(&first, &another));
        assert!(near < 0.6 && near < far / 4.0, "{style:?}: {near} {far}");
    }
}

#[test]
fn shade_is_darker_than_light_and_letters_can_be_read() {
    let shape = sample(480, 320);
    // On the ball: toward the light, away from it, and the bar in its middle.
    let (light, shade, bar) = ((160, 125), (235, 205), (192, 160));
    for style in [Style::Render, Style::Ink, Style::Pencil, Style::Wash] {
        let image = draw(&shape, style, 1);
        let (light, shade, bar) = (
            around(&image, light.0, light.1, 6),
            around(&image, shade.0, shade.1, 6),
            around(&image, bar.0, bar.1, 3),
        );
        assert!(light > shade + 40.0, "{style:?}: {light} {shade}");
        assert!(bar > 200.0, "{style:?}: {bar}");
        // Just below the bar, on the same ball.
        let beside = around(&image, 192, 160 + 20, 4);
        assert!(bar > beside + 15.0, "{style:?}: {bar} beside {beside}");
    }
}

#[test]
fn outlines_are_heavier_than_edges_within() {
    let shape = sample(480, 320);
    let lines = find(&shape, &Grid::new(480, 320));
    let level = |x: f32, y: f32| {
        let near = |path: &&lines::Path| {
            let close = |at: &(u32, u32)| (at.0 as f32 - x).hypot(at.1 as f32 - y) < 4.0;
            path.at.iter().any(close)
        };
        let found = lines.paths.iter().filter(near).map(|path| path.level);
        found.fold(0.0, f32::max)
    };
    assert!(level(96.0, 160.0) > 3.0, "the ball before the paper");
    assert!(level(192.0, 148.0) < 2.0, "a seam on it");
}

#[test]
fn a_picture_with_nothing_or_full_of_it_is_drawn() {
    let mut shape = sample(64, 48);
    for id in [0, 4] {
        shape.ids.fill(id);
        for (_, style) in Style::ALL {
            assert_eq!(draw(&shape, style, 1).width(), 64);
        }
    }
}

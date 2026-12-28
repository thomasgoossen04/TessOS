//! 3D models: reading them, drawing them on the processor, and a stage in a window to turn them on.

pub mod draw;
pub mod scene;
mod stage;

pub use draw::{Camera, Drawn, Look, draw};
pub use scene::{Scene, Vec3};
pub use stage::Stage;

use g1::uic::{tr, trn};

/// The yaw and pitch a model is first seen from.
pub const CORNER: (f32, f32) = (0.6, 0.35);

pub fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

/// Meters, or smaller units for small things.
pub fn length(meters: f32) -> String {
    match meters {
        m if m >= 1.0 => format!("{m:.2} m"),
        m if m >= 0.01 => format!("{:.1} cm", m * 100.0),
        m => format!("{:.1} mm", m * 1000.0),
    }
}

/// How large it is as Blender has it: x, y and z, with z up.
pub fn sizes(low: Vec3, high: Vec3) -> String {
    let [x, y, z] = scene::sub(high, low);
    [x, z, y].map(length).join(" × ")
}

pub fn summary(scene: &Scene) -> String {
    let parts = trn!(scene.parts.len() as u64, "{n} part", "{n} parts");
    let triangles = trn!(
        scene.triangles.len() as u64,
        "{n} triangle",
        "{n} triangles"
    );
    let size = sizes(scene.low, scene.high);
    tr!(
        "{parts}, {triangles}, {size} (x, y, z with z up).",
        parts = parts,
        triangles = triangles,
        size = size
    )
}

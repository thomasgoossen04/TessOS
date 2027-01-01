//! Makes a picture of a model: Blender renders it, and `sketch` draws it by hand.

use std::path::Path;
use std::time::Duration;

use g1::llm::JsonValue;
use g1::ui::Image;
use tess_code_executor::protocol::Still;

use super::blender::{self, Folder, Job, Watch};
use super::making::{Busy, Step};
use super::sketch::{self, Shape, Style};

/// How long Blender may take for a draft, and for a final picture.
const DRAFT: Duration = Duration::from_secs(5 * 60);
const FINAL: Duration = Duration::from_secs(60 * 60);

pub(crate) struct Made {
    pub image: Image,
    /// What rendered it, such as the name of a graphics card.
    pub device: String,
}

/// Renders `model` as `still` says and keeps what it was made from in `source`.
pub(crate) fn make(
    model: &Path,
    still: &Still,
    source: &Path,
    busy: &Busy,
    is_stopped: &(dyn Fn() -> bool + Sync),
) -> Result<Made, String> {
    let style = Style::ALL
        .into_iter()
        .find(|(name, _)| *name == still.style)
        .map_or(Style::Render, |(_, style)| style);
    let is_final = still.quality == "final";
    let (width, height) = match (still.width, still.height) {
        (0, _) | (_, 0) if is_final => (2400, 1700),
        (0, _) | (_, 0) => (1200, 850),
        sides => sides,
    };
    // Strokes hide the grain of a render, so a drawing needs less of it.
    let samples = match (style, is_final) {
        (Style::Silhouette, _) => 8,
        (Style::Render, true) => 512,
        (_, true) => 192,
        (_, false) => 48,
    };
    let or = |value: f64, usual: f64| if value == 0.0 { usual } else { value };
    let folder = Folder::new()?;
    let path = |path: &Path| path.to_string_lossy().into_owned().into();
    let about = JsonValue::object([
        ("folder", path(&folder.0)),
        ("source", path(source)),
        ("from", still.from.as_str().into()),
        ("part", still.part.as_str().into()),
        ("lights", still.lights.as_str().into()),
        ("lens", or(still.lens, 50.0).into()),
        ("roll", still.roll.into()),
        ("zoom", or(still.zoom, 1.0).into()),
        ("width", f64::from(width).into()),
        ("height", f64::from(height).into()),
        ("samples", f64::from(samples).into()),
        ("seed", ((still.seed & 0x7FFF_FFFF) as f64).into()),
        ("ground", still.ground.into()),
        ("passes", style.needs_shape().into()),
    ]);
    let job = Job {
        model: Some(model),
        still: Some(&about),
        ..Job::default()
    };
    let watch = Watch {
        patience: if is_final { FINAL } else { DRAFT },
        is_stopped,
        heard: &|line| busy.heard(line),
    };
    let report = blender::run_watched(&job, &watch)?;
    busy.step(Step::Drawing);
    let shape = read(&folder.0, width as usize, height as usize, &report.still)?;
    let image = sketch::draw(&shape, style, still.seed);
    if is_stopped() {
        return Err(blender::STOPPED.into());
    }
    let device = report.still.get("device").and_then(JsonValue::as_str);
    Ok(Made {
        image,
        device: device.unwrap_or_default().to_owned(),
    })
}

/// Reads what `still.py` wrote.
fn read(folder: &Path, width: usize, height: usize, about: &JsonValue) -> Result<Shape, String> {
    let count = width * height;
    let bytes = |name: &str, each: usize| -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(folder.join(name)).map_err(|e| format!("no {name}: {e}"))?;
        if bytes.len() == count * each {
            Ok(bytes)
        } else {
            Err(format!("Blender wrote a {name} of another size."))
        }
    };
    let words = |bytes: &[u8]| -> Vec<[u8; 4]> { bytes.as_chunks::<4>().0.to_vec() };
    let mut shape = Shape {
        width,
        height,
        light: words(&bytes("beauty", 4)?),
        scale: Shape::scale_for(width, height),
        ..Shape::default()
    };
    if about.get("camera").is_none() {
        return Ok(shape);
    }
    let floats = |bytes: Vec<u8>| -> Vec<f32> {
        words(&bytes).into_iter().map(f32::from_le_bytes).collect()
    };
    shape.normal = floats(bytes("normal", 12)?).as_chunks::<3>().0.to_vec();
    shape.depth = floats(bytes("depth", 4)?);
    shape.ids = words(&bytes("ids", 4)?)
        .into_iter()
        .map(u32::from_le_bytes)
        .collect();
    let numbers = |value: &JsonValue| -> Vec<f32> {
        let numbers = value.items().iter().filter_map(JsonValue::as_f64);
        numbers.map(|v| v as f32).collect()
    };
    let rows = |key: &str| -> Vec<Vec<f32>> {
        let rows = about.get(key).map(JsonValue::items).unwrap_or_default();
        rows.iter().map(numbers).collect()
    };
    let three = |rows: &[Vec<f32>], at: usize| -> Result<[f32; 3], String> {
        let row = rows.get(at).and_then(|row| row.as_slice().try_into().ok());
        row.ok_or_else(|| "Blender's report lacks the camera.".to_owned())
    };
    let (camera, axes) = (rows("camera"), rows("axes"));
    (shape.right, shape.up) = (three(&camera, 0)?, three(&camera, 1)?);
    shape.axes = [three(&axes, 0)?, three(&axes, 1)?];
    shape.focal = about
        .get("focal")
        .and_then(JsonValue::as_f64)
        .unwrap_or(1.4) as f32;
    let guides = about.get("guides").map(JsonValue::items);
    for guide in guides.unwrap_or_default() {
        let points = guide.items().iter().map(numbers);
        let points: Vec<[f32; 2]> = points
            .filter_map(|point| point.as_slice().try_into().ok())
            .collect();
        if points.len() >= 2 {
            shape.guides.push(points);
        }
    }
    Ok(shape)
}

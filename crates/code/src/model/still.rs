//! Makes a picture of a model: Blender renders it, and `sketch` draws it by hand.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use g1::llm::JsonValue;
use g1::ui::Image;
use tess_code_executor::protocol::Still;

use super::blender::{self, Folder, Job, Watch};
use super::making::{Busy, Step};
use super::sheet::Place;
use super::sketch::{self, Shape, Style};

/// How long Blender may take for a draft, and for a final picture.
const DRAFT: Duration = Duration::from_secs(5 * 60);
const FINAL: Duration = Duration::from_secs(60 * 60);

pub(crate) struct Made {
    pub image: Image,
    /// What rendered it, such as the name of a graphics card.
    pub device: String,
}

/// What of a model is shown.
#[derive(Debug, Clone, Default)]
pub(crate) struct About {
    pub still: Still,
    /// How deep it is cut open from the front, from 0 to 1.
    pub cut: f32,
    /// Parts that are left out, with what hangs under them.
    pub hide: Vec<String>,
    /// For a sheet, which wants to know where the parts are and gets a flat model without room around it.
    pub is_view: bool,
}

/// What Blender made of it.
pub(crate) struct Shown {
    pub shape: Shape,
    pub places: BTreeMap<String, Place>,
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
    let about = About {
        still: still.clone(),
        ..About::default()
    };
    let wants = (true, style.needs_shape());
    let shown = show(model, &about, wants, Some(source), busy, is_stopped)?;
    busy.step(Step::Drawing);
    let image = sketch::draw(&shown.shape, style, still.seed);
    if is_stopped() {
        return Err(blender::STOPPED.into());
    }
    Ok(Made {
        image,
        device: shown.device,
    })
}

/// Has Blender look at a model, at its light, its shape or both.
pub(crate) fn show(
    model: &Path,
    about: &About,
    (light, shape): (bool, bool),
    source: Option<&Path>,
    busy: &Busy,
    is_stopped: &(dyn Fn() -> bool + Sync),
) -> Result<Shown, String> {
    let still = &about.still;
    let is_final = still.quality == "final";
    let (width, height) = match (still.width, still.height) {
        (0, _) | (_, 0) if is_final => (2400, 1700),
        (0, _) | (_, 0) => (1200, 850),
        sides => sides,
    };
    // Strokes hide the grain of a render, so a drawing needs less of it.
    let samples = match (still.style.as_str(), is_final) {
        ("silhouette", _) => 8,
        ("render" | "", true) => 512,
        (_, true) => 192,
        (_, false) => 48,
    };
    let or = |value: f64, usual: f64| if value == 0.0 { usual } else { value };
    let folder = Folder::new()?;
    let path = |path: &Path| path.to_string_lossy().into_owned().into();
    let hide = about.hide.iter().map(|name| name.as_str().into()).collect();
    let about = JsonValue::object([
        ("folder", path(&folder.0)),
        ("source", source.map_or(JsonValue::Null, path)),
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
        ("flat", still.flat.into()),
        ("tight", about.is_view.into()),
        ("cut", f64::from(about.cut).into()),
        ("hide", JsonValue::Array(hide)),
        ("light", light.into()),
        ("passes", shape.into()),
        ("places", about.is_view.into()),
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
    let device = report.still.get("device").and_then(JsonValue::as_str);
    Ok(Shown {
        shape: read(&folder.0, (width, height), light, &report.still)?,
        places: places(&report.still),
        device: device.unwrap_or_default().to_owned(),
    })
}

fn places(about: &JsonValue) -> BTreeMap<String, Place> {
    let Some(JsonValue::Object(all)) = about.get("places") else {
        return BTreeMap::new();
    };
    let numbers = |value: &JsonValue, key: &str| -> Vec<f32> {
        let numbers = value.get(key).map(JsonValue::items).unwrap_or_default();
        numbers
            .iter()
            .filter_map(JsonValue::as_f64)
            .map(|v| v as f32)
            .collect()
    };
    let places = all.iter().filter_map(|(name, place)| {
        let place = Place {
            area: numbers(place, "box").try_into().ok()?,
            spot: numbers(place, "spot").try_into().ok(),
        };
        Some((name.clone(), place))
    });
    places.collect()
}

/// Reads what `still.py` wrote.
fn read(folder: &Path, asked: (u32, u32), light: bool, about: &JsonValue) -> Result<Shape, String> {
    let size = about.get("size").map(JsonValue::items).unwrap_or_default();
    let (width, height) = match size {
        [width, height] => (width.as_f64(), height.as_f64()),
        _ => (None, None),
    };
    let side = |made: Option<f64>, most: u32| {
        // A view may be smaller than its room, and never larger.
        let made = made.filter(|side| (1.0..=f64::from(most.max(16)) + 1.0).contains(side));
        made.map(|side| side as usize)
            .ok_or("Blender's report lacks the size.")
    };
    let (width, height) = (side(width, asked.0)?, side(height, asked.1)?);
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
        light: if light {
            words(&bytes("beauty", 4)?)
        } else {
            vec![[0; 4]; count]
        },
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
    let finest = about.get("finest").and_then(JsonValue::as_f64);
    shape.finest = finest.unwrap_or(0.0) as f32;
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

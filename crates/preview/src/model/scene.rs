//! A 3D model as triangles with materials, read from glTF, OBJ, STL and PLY files. +Y is up and the front
//! faces +Z, as in glTF.

use std::path::{Component, Path};

use g1::llm::JsonValue;
use g1::uic::tr;

/// The largest file and the most triangles that are read.
pub const LARGEST: u64 = 512 << 20;
const MOST: usize = 4_000_000;

pub type Vec3 = [f32; 3];

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub name: String,
    /// Colors are linear.
    pub color: Vec3,
    pub alpha: f32,
    /// What is less opaque isn't there at all.
    pub cutoff: f32,
    pub is_clear: bool,
    pub metallic: f32,
    pub roughness: f32,
    pub glow: Vec3,
    pub picture: Option<usize>,
    /// Has the roughness in its green and the metal in its blue channel.
    pub surface: Option<usize>,
}

impl Default for Material {
    fn default() -> Material {
        Material {
            name: String::new(),
            color: [0.6; 3],
            alpha: 1.0,
            cutoff: 0.0,
            is_clear: false,
            metallic: 0.0,
            roughness: 0.7,
            glow: [0.0; 3],
            picture: None,
            surface: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub triangles: usize,
    pub low: Vec3,
    pub high: Vec3,
    /// The material of its first triangle.
    pub material: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Corner {
    pub at: Vec3,
    pub normal: Vec3,
    pub uv: [f32; 2],
    pub color: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    pub corners: [Corner; 3],
    pub material: u32,
    pub part: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub parts: Vec<Part>,
    pub materials: Vec<Material>,
    pub pictures: Vec<Picture>,
    pub triangles: Vec<Triangle>,
    pub low: Vec3,
    pub high: Vec3,
}

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn times(a: Vec3, by: f32) -> Vec3 {
    a.map(|v| v * by)
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Zero stays zero.
pub fn unit(a: Vec3) -> Vec3 {
    let length = dot(a, a).sqrt();
    if length > 0.0 {
        times(a, 1.0 / length)
    } else {
        a
    }
}

/// Whether [`read`] takes a file with this extension.
pub fn reads(path: &Path) -> bool {
    ["glb", "gltf", "obj", "stl", "ply"].contains(&extension(path).as_str())
}

pub fn extension(path: &Path) -> String {
    let extension = path.extension().unwrap_or_default();
    extension.to_string_lossy().to_ascii_lowercase()
}

fn contents(path: &Path) -> Result<Vec<u8>, String> {
    let failed = |e| {
        tr!(
            "can't read {path}: {error}",
            path = path.display(),
            error = e
        )
    };
    let info = std::fs::metadata(path).map_err(failed)?;
    if !info.is_file() || info.len() > LARGEST {
        return Err(tr!("{path} is too large.", path = path.display()));
    }
    std::fs::read(path).map_err(failed)
}

/// Reads a file that `path` names, which can only be in its folder.
fn beside(
    path: &Path,
    get: &dyn Fn(&Path) -> Result<Vec<u8>, String>,
    name: &str,
) -> Result<Vec<u8>, String> {
    let name = unescape(name);
    let is_inside = Path::new(&name)
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if !is_inside {
        return Err(tr!("{name} isn't in the folder of the model.", name = name));
    }
    get(&path.with_file_name(name))
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = text.get(at + 1..at + 3);
        let code = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        match code.filter(|_| bytes[at] == b'%') {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads a model. Pictures that can't be read are left out.
pub fn read(path: &Path) -> Result<Scene, String> {
    read_with(path, &contents)
}

type Neighbor<'a> = dyn Fn(&str) -> Result<Vec<u8>, String> + 'a;

/// Reads a model and its local resources from the same source, such as a Git revision.
pub fn read_with(
    path: &Path,
    get: &dyn Fn(&Path) -> Result<Vec<u8>, String>,
) -> Result<Scene, String> {
    let bytes = get(path)?;
    let neighbor = |name: &str| beside(path, get, name);
    let mut scene = match extension(path).as_str() {
        "glb" | "gltf" => gltf(&neighbor, &bytes)?,
        "obj" => obj(&neighbor, &String::from_utf8_lossy(&bytes))?,
        "stl" => stl(&bytes)?,
        "ply" => ply(&bytes)?,
        other => return Err(tr!("A .{ext} file can't be shown.", ext = other)),
    };
    scene.finish()?;
    Ok(scene)
}

impl Scene {
    fn add_part(&mut self, name: &str) -> u32 {
        self.parts.push(Part {
            name: name.into(),
            ..Part::default()
        });
        self.parts.len() as u32 - 1
    }

    /// Works out normals that are missing and the sizes, and leaves out what can't be drawn.
    fn finish(&mut self) -> Result<(), String> {
        let is_real = |t: &Triangle| t.corners.iter().all(|c| c.at.iter().all(|v| v.is_finite()));
        self.triangles.retain(is_real);
        if self.triangles.is_empty() {
            return Err(tr!("There are no faces in it."));
        }
        if self.materials.is_empty() {
            self.materials.push(Material::default());
        }
        let last = self.materials.len() as u32 - 1;
        (self.low, self.high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for part in &mut self.parts {
            (part.low, part.high) = ([f32::MAX; 3], [f32::MIN; 3]);
        }
        for triangle in &mut self.triangles {
            triangle.material = triangle.material.min(last);
            let [a, b, c] = triangle.corners.map(|corner| corner.at);
            let flat = unit(cross(sub(b, a), sub(c, a)));
            let part = &mut self.parts[triangle.part as usize];
            if part.triangles == 0 {
                part.material = triangle.material;
            }
            part.triangles += 1;
            for corner in &mut triangle.corners {
                corner.normal = unit(corner.normal);
                let length = dot(corner.normal, corner.normal);
                if length.is_nan() || length < 0.5 {
                    corner.normal = flat;
                }
                for i in 0..3 {
                    part.low[i] = part.low[i].min(corner.at[i]);
                    part.high[i] = part.high[i].max(corner.at[i]);
                }
            }
        }
        // A part without faces has nothing to show or choose.
        let mut kept = 0;
        let places: Vec<u32> = self
            .parts
            .iter()
            .map(|part| {
                kept += u32::from(part.triangles > 0);
                kept.saturating_sub(1)
            })
            .collect();
        for triangle in &mut self.triangles {
            triangle.part = places[triangle.part as usize];
        }
        self.parts.retain(|part| part.triangles > 0);
        for part in &self.parts {
            for i in 0..3 {
                self.low[i] = self.low[i].min(part.low[i]);
                self.high[i] = self.high[i].max(part.high[i]);
            }
        }
        Ok(())
    }
}

type Matrix = [[f32; 4]; 4];

const STILL: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Matrices are lists of columns.
fn product(a: &Matrix, b: &Matrix) -> Matrix {
    b.map(|column| std::array::from_fn(|row| (0..4).map(|i| a[i][row] * column[i]).sum()))
}

fn point(m: &Matrix, p: Vec3) -> Vec3 {
    std::array::from_fn(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2] + m[3][i])
}

/// How the matrix turns normals: its cofactors, which also hold up when it stretches.
fn turned(m: &Matrix, n: Vec3) -> Vec3 {
    let [x, y, z] = [0, 1, 2].map(|i| [m[i][0], m[i][1], m[i][2]]);
    let sum = add(
        add(times(cross(y, z), n[0]), times(cross(z, x), n[1])),
        times(cross(x, y), n[2]),
    );
    let mirrors = dot(x, cross(y, z)) < 0.0;
    if mirrors { times(sum, -1.0) } else { sum }
}

fn number(value: &JsonValue, key: &str, or: f32) -> f32 {
    let number = value.get(key).and_then(JsonValue::as_f64);
    number.map_or(or, |number| number as f32)
}

fn index(value: &JsonValue, key: &str) -> Option<usize> {
    value.get(key)?.as_u64().map(|index| index as usize)
}

fn numbers<const N: usize>(value: &JsonValue, key: &str, or: [f32; N]) -> [f32; N] {
    let Some(list) = value.get(key).map(JsonValue::items) else {
        return or;
    };
    std::array::from_fn(|i| {
        list.get(i)
            .and_then(JsonValue::as_f64)
            .map_or(or[i], |v| v as f32)
    })
}

fn list<'a>(value: &'a JsonValue, key: &str) -> &'a [JsonValue] {
    value.get(key).map_or(&[], JsonValue::items)
}

fn text<'a>(value: &'a JsonValue, key: &str) -> &'a str {
    value.get(key).and_then(JsonValue::as_str).unwrap_or("")
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for byte in text.bytes().take_while(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// The JSON of a glTF file with its buffers.
struct Gltf {
    json: JsonValue,
    buffers: Vec<Vec<u8>>,
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// What a glTF file refers to by an address: data inside it, or a file beside it.
fn resource(neighbor: &Neighbor<'_>, uri: &str) -> Result<Vec<u8>, String> {
    if let Some(data) = uri.strip_prefix("data:") {
        let data = data.split_once(";base64,").and_then(|(_, d)| base64(d));
        return data.ok_or_else(|| tr!("It has data that can't be read."));
    }
    neighbor(uri)
}

impl Gltf {
    fn open(neighbor: &Neighbor<'_>, bytes: &[u8]) -> Result<Gltf, String> {
        let broken = || tr!("It is cut off or not a glTF file.");
        let (json, mut own) = if bytes.starts_with(b"glTF") {
            let (mut at, mut json, mut data) = (12, None, None);
            while let (Some(length), Some(kind)) = (u32_at(bytes, at), u32_at(bytes, at + 4)) {
                let end = at + 8 + length as usize;
                let chunk = bytes.get(at + 8..end).ok_or_else(broken)?;
                match kind {
                    0x4E4F_534A => json = Some(chunk),
                    0x004E_4942 => data = Some(chunk.to_vec()),
                    _ => {}
                }
                at = end;
            }
            (json.ok_or_else(broken)?, data)
        } else {
            (bytes, None)
        };
        let json = std::str::from_utf8(json).map_err(|_| broken())?;
        let json = JsonValue::parse(json.trim_end_matches('\0')).map_err(|_| broken())?;
        for needed in list(&json, "extensionsRequired") {
            let name = needed.as_str().unwrap_or("");
            if name.contains("draco") || name.contains("meshopt") {
                return Err(tr!(
                    "Its shapes are compressed. Export it without compression."
                ));
            }
        }
        let mut buffers = Vec::new();
        for buffer in list(&json, "buffers") {
            buffers.push(match text(buffer, "uri") {
                "" => own.take().ok_or_else(broken)?,
                uri => resource(neighbor, uri)?,
            });
        }
        Ok(Gltf { json, buffers })
    }

    fn at(&self, key: &str, index: usize) -> Option<&JsonValue> {
        list(&self.json, key).get(index)
    }

    /// The bytes of a view, and the distance between its elements if it has one.
    fn view(&self, index_: usize) -> Option<(&[u8], Option<usize>)> {
        let view = self.at("bufferViews", index_)?;
        let start = index(view, "byteOffset").unwrap_or(0);
        let end = start.checked_add(index(view, "byteLength")?)?;
        let bytes = self.buffers.get(index(view, "buffer")?)?.get(start..end)?;
        Some((bytes, index(view, "byteStride")))
    }

    /// The elements of an accessor, each with as many of its numbers as fit `N`.
    fn read<const N: usize>(&self, accessor: usize) -> Option<Vec<[f32; N]>> {
        let accessor = self.at("accessors", accessor)?;
        let count = index(accessor, "count")?;
        if count > MOST * 3 || accessor.get("sparse").is_some() {
            return None;
        }
        let width = match text(accessor, "type") {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => return None,
        };
        let is_scaled = accessor.get("normalized").and_then(JsonValue::as_bool) == Some(true);
        let kind = index(accessor, "componentType")?;
        let (size, most) = match kind {
            5120 => (1, 127.0),
            5121 => (1, 255.0),
            5122 => (2, 32767.0),
            5123 => (2, 65535.0),
            5125 | 5126 => (4, 1.0),
            _ => return None,
        };
        let scale = if is_scaled { 1.0 / most } else { 1.0 };
        let (bytes, stride) = self.view(index(accessor, "bufferView")?)?;
        let bytes = bytes.get(index(accessor, "byteOffset").unwrap_or(0)..)?;
        let stride = stride.unwrap_or(width * size);
        let used = count.checked_sub(1).map_or(Some(0), |last| {
            last.checked_mul(stride)?.checked_add(width * size)
        })?;
        if used > bytes.len() {
            return None;
        }
        let read = |at: usize| match kind {
            5120 => f32::from(bytes[at] as i8),
            5121 => f32::from(bytes[at]),
            5122 => f32::from(i16::from_le_bytes([bytes[at], bytes[at + 1]])),
            5123 => f32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]])),
            _ => f32::from_bits(u32_at(bytes, at).unwrap_or(0)),
        };
        let element = |i: usize| {
            std::array::from_fn(|n| {
                if n < width {
                    read(i * stride + n * size) * scale
                } else {
                    0.0
                }
            })
        };
        Some((0..count).map(element).collect())
    }

    /// Indices can be too large for the numbers of `read`.
    fn indices(&self, accessor: usize) -> Option<Vec<usize>> {
        let about = self.at("accessors", accessor)?;
        if index(about, "componentType")? != 5125 {
            let read = self.read::<1>(accessor)?;
            return Some(read.into_iter().map(|[v]| v as usize).collect());
        }
        let (bytes, _) = self.view(index(about, "bufferView")?)?;
        let start = index(about, "byteOffset").unwrap_or(0);
        let end = start.checked_add(index(about, "count")?.checked_mul(4)?)?;
        let bytes = bytes.get(start..end)?;
        let four = bytes.as_chunks::<4>().0;
        Some(
            four.iter()
                .map(|b| u32::from_le_bytes(*b) as usize)
                .collect(),
        )
    }

    fn material(
        &self,
        about: &JsonValue,
        picture: &impl Fn(&JsonValue, &str) -> Option<usize>,
    ) -> Material {
        let none = JsonValue::Null;
        let base = about.get("pbrMetallicRoughness").unwrap_or(&none);
        let [r, g, b, alpha] = numbers(base, "baseColorFactor", [1.0; 4]);
        let extensions = about.get("extensions").unwrap_or(&none);
        let strength = extensions.get("KHR_materials_emissive_strength");
        let strength = strength.map_or(1.0, |s| number(s, "emissiveStrength", 1.0));
        // Glass that lets light through is drawn as thin.
        let through = extensions.get("KHR_materials_transmission");
        let through = through.map_or(0.0, |t| number(t, "transmissionFactor", 0.0));
        let mode = text(about, "alphaMode");
        let is_clear = mode == "BLEND" || through > 0.0;
        Material {
            name: text(about, "name").into(),
            color: [r, g, b],
            alpha: if is_clear {
                alpha * (1.0 - 0.75 * through)
            } else {
                1.0
            },
            cutoff: if mode == "MASK" {
                number(about, "alphaCutoff", 0.5)
            } else {
                0.0
            },
            is_clear,
            metallic: number(base, "metallicFactor", 1.0),
            roughness: number(base, "roughnessFactor", 1.0),
            glow: times(numbers(about, "emissiveFactor", [0.0; 3]), strength),
            picture: picture(base, "baseColorTexture"),
            surface: picture(base, "metallicRoughnessTexture"),
        }
    }

    fn shape(
        &self,
        scene: &mut Scene,
        mesh: usize,
        part: u32,
        place: &Matrix,
    ) -> Result<(), String> {
        let Some(mesh) = self.at("meshes", mesh) else {
            return Ok(());
        };
        for primitive in list(mesh, "primitives") {
            let mode = index(primitive, "mode").unwrap_or(4);
            // Points and lines.
            if mode < 4 {
                continue;
            }
            let none = JsonValue::Null;
            let attributes = primitive.get("attributes").unwrap_or(&none);
            let broken = || tr!("It has shapes that can't be read.");
            let at = index(attributes, "POSITION").ok_or_else(broken)?;
            let at = self.read::<3>(at).ok_or_else(broken)?;
            let normals = index(attributes, "NORMAL").and_then(|i| self.read::<3>(i));
            let uvs = index(attributes, "TEXCOORD_0").and_then(|i| self.read::<2>(i));
            let colors = index(attributes, "COLOR_0").and_then(|i| self.read::<3>(i));
            let order = match index(primitive, "indices") {
                Some(indices) => self.indices(indices).ok_or_else(broken)?,
                None => (0..at.len()).collect(),
            };
            let corner = |i: usize| {
                let of = |list: &Option<Vec<Vec3>>| list.as_ref()?.get(i).copied();
                Some(Corner {
                    at: point(place, *at.get(i)?),
                    normal: turned(place, of(&normals).unwrap_or_default()),
                    uv: uvs
                        .as_ref()
                        .and_then(|uvs| uvs.get(i).copied())
                        .unwrap_or_default(),
                    color: of(&colors).unwrap_or([1.0; 3]),
                })
            };
            // What has no material uses the one after the file's own.
            let material = index(primitive, "material").unwrap_or(scene.materials.len() - 1);
            let count = match mode {
                4 => order.len() / 3,
                _ => order.len().saturating_sub(2),
            };
            if scene.triangles.len() + count > MOST {
                return Err(tr!("It has too many faces to show."));
            }
            for n in 0..count {
                let three = match mode {
                    4 => [3 * n, 3 * n + 1, 3 * n + 2],
                    5 if n % 2 == 1 => [n + 1, n, n + 2],
                    5 => [n, n + 1, n + 2],
                    _ => [0, n + 1, n + 2],
                };
                let [Some(a), Some(b), Some(c)] = three.map(|i| corner(order[i])) else {
                    return Err(broken());
                };
                scene.triangles.push(Triangle {
                    corners: [a, b, c],
                    material: material as u32,
                    part,
                });
            }
        }
        Ok(())
    }
}

fn placed(node: &JsonValue) -> Matrix {
    if node.get("matrix").is_some() {
        let all = numbers::<16>(node, "matrix", [0.0; 16]);
        return std::array::from_fn(|c| std::array::from_fn(|r| all[c * 4 + r]));
    }
    let [x, y, z, w] = numbers(node, "rotation", [0.0, 0.0, 0.0, 1.0]);
    let size = numbers(node, "scale", [1.0; 3]);
    let [tx, ty, tz] = numbers(node, "translation", [0.0; 3]);
    let turn = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let column = |i: usize| {
        let [a, b, c] = times(turn[i], size[i]);
        [a, b, c, 0.0]
    };
    [column(0), column(1), column(2), [tx, ty, tz, 1.0]]
}

fn gltf(neighbor: &Neighbor<'_>, bytes: &[u8]) -> Result<Scene, String> {
    let file = Gltf::open(neighbor, bytes)?;
    let mut scene = Scene::default();
    // The place of each image of the file among the pictures.
    let mut images = Vec::new();
    for image in list(&file.json, "images") {
        let bytes = match (index(image, "bufferView"), text(image, "uri")) {
            (Some(view), _) => file.view(view).map(|(bytes, _)| bytes.to_vec()),
            (None, uri) => resource(neighbor, uri).ok(),
        };
        images.push(bytes.and_then(|bytes| picture(&bytes, &mut scene)));
    }
    let find = |of: &JsonValue, key: &str| {
        let texture = file.at("textures", index(of.get(key)?, "index")?)?;
        *images.get(index(texture, "source")?)?
    };
    for about in list(&file.json, "materials") {
        scene.materials.push(file.material(about, &find));
    }
    scene.materials.push(Material::default());

    let nodes = list(&file.json, "nodes");
    let shown = index(&file.json, "scene").unwrap_or(0);
    let roots: Vec<usize> = match file.at("scenes", shown) {
        Some(scene) => list(scene, "nodes")
            .iter()
            .filter_map(|node| node.as_u64().map(|node| node as usize))
            .collect(),
        None => (0..nodes.len()).collect(),
    };
    let mut left: Vec<(usize, Matrix)> = roots.into_iter().rev().map(|n| (n, STILL)).collect();
    // A node has one parent, so a file that goes round in circles is noticed by its count.
    let mut seen = 0;
    while let Some((at, parent)) = left.pop() {
        seen += 1;
        let Some(node) = nodes.get(at).filter(|_| seen <= nodes.len()) else {
            return Err(tr!("Its parts refer to each other wrongly."));
        };
        let place = product(&parent, &placed(node));
        if let Some(mesh) = index(node, "mesh") {
            let name = match text(node, "name") {
                "" => file
                    .at("meshes", mesh)
                    .map_or("", |mesh| text(mesh, "name")),
                name => name,
            };
            let part = scene.add_part(name);
            // The bones place a mesh that has them, and at rest they leave it where it is.
            let place = if node.get("skin").is_some() {
                STILL
            } else {
                place
            };
            file.shape(&mut scene, mesh, part, &place)?;
        }
        for child in list(node, "children").iter().rev() {
            left.extend(child.as_u64().map(|child| (child as usize, place)));
        }
    }
    Ok(scene)
}

/// Adds a picture to the scene, unless it can't be read.
fn picture(bytes: &[u8], scene: &mut Scene) -> Option<usize> {
    let image = g1::doc::decode_image(bytes).ok()?;
    scene.pictures.push(Picture {
        width: image.width() as usize,
        height: image.height() as usize,
        pixels: image.pixels().as_chunks::<4>().0.to_vec(),
    });
    Some(scene.pictures.len() - 1)
}

/// The materials of an MTL file.
fn mtl(neighbor: &Neighbor<'_>, source: &str, scene: &mut Scene) {
    for line in source.lines() {
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let rest = line.trim_start()[key.len()..].trim();
        if key == "newmtl" {
            scene.materials.push(Material {
                name: rest.into(),
                ..Material::default()
            });
            continue;
        }
        let values: Vec<f32> = words.map_while(|word| word.parse().ok()).collect();
        let first = values.first().copied();
        let color = values.first_chunk::<3>().copied();
        // Pictures are read before the material is borrowed.
        let map = if key == "map_Kd" {
            // Options come before the name.
            let name = rest.rsplit(' ').next().unwrap_or(rest);
            let bytes = neighbor(rest).or_else(|_| neighbor(name));
            bytes.ok().and_then(|bytes| picture(&bytes, scene))
        } else {
            None
        };
        let Some(material) = scene.materials.last_mut() else {
            continue;
        };
        match (key, first) {
            ("Kd", _) => material.color = color.unwrap_or(material.color),
            ("Ke", _) => material.glow = color.unwrap_or(material.glow),
            ("d", Some(alpha)) => material.alpha = alpha,
            ("Tr", Some(through)) => material.alpha = 1.0 - through,
            ("Pm", Some(metallic)) => material.metallic = metallic,
            ("Pr", Some(roughness)) => material.roughness = roughness,
            // Shininess goes from 0 to 1000.
            ("Ns", Some(shine)) => {
                material.roughness = 1.0 - (shine / 1000.0).clamp(0.0, 1.0).sqrt()
            }
            ("map_Kd", _) => material.picture = map,
            _ => {}
        }
        material.is_clear = material.alpha < 1.0;
    }
}

fn obj(neighbor: &Neighbor<'_>, source: &str) -> Result<Scene, String> {
    let mut scene = Scene::default();
    let (mut points, mut uvs, mut normals) = (Vec::new(), Vec::new(), Vec::new());
    let mut material = 0;
    let mut part = None;
    for line in source.lines() {
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let rest = line.trim_start()[key.len()..].trim();
        let mut three = || {
            let mut next = || words.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
            [next(), next(), next()]
        };
        match key {
            "v" => points.push(three()),
            "vn" => normals.push(three()),
            "vt" => {
                let [u, v, _]: Vec3 = three();
                uvs.push([u, 1.0 - v]);
            }
            "o" | "g" => part = Some(scene.add_part(rest)),
            "mtllib" => {
                if let Ok(bytes) = neighbor(rest) {
                    mtl(neighbor, &String::from_utf8_lossy(&bytes), &mut scene);
                }
            }
            "usemtl" => {
                let known = scene.materials.iter().position(|m| m.name == rest);
                material = known.unwrap_or_else(|| {
                    scene.materials.push(Material {
                        name: rest.into(),
                        ..Material::default()
                    });
                    scene.materials.len() - 1
                });
            }
            "f" => {
                let corner = |word: &str| {
                    // Counted from 1, or from the end when negative.
                    let mut at = word.split('/').map(|n| n.parse::<i64>().ok());
                    let find = |n: Option<i64>, length: usize| match n? {
                        n if n > 0 => Some(n as usize - 1),
                        n => length.checked_sub(n.unsigned_abs() as usize),
                    };
                    let p = find(at.next()?, points.len())?;
                    let uv = find(at.next().flatten(), uvs.len());
                    let n = find(at.next().flatten(), normals.len());
                    Some(Corner {
                        at: *points.get(p)?,
                        uv: uv.and_then(|i| uvs.get(i).copied()).unwrap_or_default(),
                        normal: n.and_then(|i| normals.get(i).copied()).unwrap_or_default(),
                        color: [1.0; 3],
                    })
                };
                let corners: Option<Vec<Corner>> = rest.split_whitespace().map(corner).collect();
                let corners =
                    corners.ok_or_else(|| tr!("It has a face with points that aren't there."))?;
                if scene.triangles.len() + corners.len() > MOST {
                    return Err(tr!("It has too many faces to show."));
                }
                let part = *part.get_or_insert_with(|| scene.add_part("model"));
                for pair in corners.get(1..).unwrap_or_default().windows(2) {
                    scene.triangles.push(Triangle {
                        corners: [corners[0], pair[0], pair[1]],
                        material: material as u32,
                        part,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(scene)
}

/// STL files are for printers, where +Z is up.
fn stl(bytes: &[u8]) -> Result<Scene, String> {
    let mut points: Vec<Vec3> = Vec::new();
    let count = u32_at(bytes, 80).unwrap_or(0) as usize;
    // In a text file those bytes are letters, which make a count far beyond its size.
    if count > 0 && bytes.len() >= 84 + count * 50 {
        if count > MOST {
            return Err(tr!("It has too many faces to show."));
        }
        for face in bytes[84..].as_chunks::<50>().0.iter().take(count) {
            let value = |i: usize| f32::from_bits(u32_at(face, 12 + i * 4).unwrap_or(0));
            points.extend((0..3).map(|c| [value(c * 3), value(c * 3 + 1), value(c * 3 + 2)]));
        }
    } else {
        let source = String::from_utf8_lossy(bytes);
        for line in source.lines() {
            if let Some(rest) = line.trim_start().strip_prefix("vertex") {
                let mut values = rest.split_whitespace().map(|v| v.parse().unwrap_or(0.0));
                let mut next = || values.next().unwrap_or(0.0);
                points.push([next(), next(), next()]);
            }
        }
    }
    let mut scene = Scene::default();
    let part = scene.add_part("model");
    for three in points.as_chunks::<3>().0 {
        let corner = |[x, y, z]: Vec3| Corner {
            at: [x, z, -y],
            color: [1.0; 3],
            ..Corner::default()
        };
        scene.triangles.push(Triangle {
            corners: three.map(corner),
            material: 0,
            part,
        });
    }
    Ok(scene)
}

/// The values of a PLY file, one after the other, in any of its three forms.
struct PlyValues<'a> {
    rest: &'a [u8],
    is_text: bool,
    is_big: bool,
}

impl PlyValues<'_> {
    fn next(&mut self, kind: &str) -> Option<f64> {
        if self.is_text {
            let start = self.rest.iter().position(|b| !b.is_ascii_whitespace())?;
            let word = &self.rest[start..];
            let end = word.iter().position(u8::is_ascii_whitespace);
            let (word, rest) = word.split_at(end.unwrap_or(word.len()));
            self.rest = rest;
            return std::str::from_utf8(word).ok()?.parse().ok();
        }
        let size = match kind {
            "char" | "uchar" | "int8" | "uint8" => 1,
            "short" | "ushort" | "int16" | "uint16" => 2,
            "double" | "float64" => 8,
            _ => 4,
        };
        let (bytes, rest) = self.rest.split_at_checked(size)?;
        self.rest = rest;
        let mut all = [0; 8];
        all[..size].copy_from_slice(bytes);
        if self.is_big {
            all[..size].reverse();
        }
        let value = u64::from_le_bytes(all);
        Some(match kind {
            "char" | "int8" => f64::from(value as i8),
            "short" | "int16" => f64::from(value as i16),
            "int" | "int32" => f64::from(value as i32),
            "float" | "float32" => f64::from(f32::from_bits(value as u32)),
            "double" | "float64" => f64::from_bits(value),
            _ => value as f64,
        })
    }
}

/// PLY files come from scanners and have their colors at the points.
fn ply(bytes: &[u8]) -> Result<Scene, String> {
    const END: &[u8] = b"end_header";
    let start = bytes.get(..64 << 10).unwrap_or(bytes);
    let end = start.windows(END.len()).position(|w| w == END);
    let end = end.ok_or_else(|| tr!("It has no header."))?;
    let header = String::from_utf8_lossy(&bytes[..end]);
    let line = bytes[end..].iter().position(|b| *b == b'\n');
    let mut values = PlyValues {
        rest: &bytes[end + line.map_or(END.len(), |at| at + 1)..],
        is_text: header.contains("format ascii"),
        is_big: header.contains("format binary_big_endian"),
    };
    // For each element its name, how many there are and its properties: a name, the kind of a value
    // and, for a list, the kind of its length.
    type Property<'a> = (&'a str, &'a str, Option<&'a str>);
    let mut elements: Vec<(&str, usize, Vec<Property>)> = Vec::new();
    for line in header.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match (words.as_slice(), elements.last_mut()) {
            (["element", name, count], _) => {
                let count = count.parse().map_err(|_| tr!("Its header is broken."))?;
                elements.push((name, count, Vec::new()));
            }
            (["property", "list", length, kind, name], Some(last)) => {
                last.2.push((name, kind, Some(length)));
            }
            (["property", kind, name], Some(last)) => last.2.push((name, kind, None)),
            _ => {}
        }
    }
    let short = || tr!("It ends too early.");
    let mut scene = Scene::default();
    let part = scene.add_part("model");
    let mut points: Vec<Corner> = Vec::new();
    for (element, count, properties) in elements {
        if count > 3 * MOST {
            return Err(tr!("It has too many points to show."));
        }
        if properties.is_empty() {
            continue;
        }
        for _ in 0..count {
            let mut point = Corner {
                color: [1.0; 3],
                ..Corner::default()
            };
            for (name, kind, length) in &properties {
                if let Some(length) = length {
                    let length = values.next(length).ok_or_else(short)? as usize;
                    let mut face = Vec::new();
                    for _ in 0..length {
                        let value = values.next(kind).ok_or_else(short)?;
                        face.push(value as usize);
                    }
                    if element != "face" || !name.starts_with("vertex_ind") {
                        continue;
                    }
                    let corners: Option<Vec<Corner>> =
                        face.iter().map(|at| points.get(*at).copied()).collect();
                    let corners = corners
                        .ok_or_else(|| tr!("It has a face with points that aren't there."))?;
                    if scene.triangles.len() + corners.len() > MOST {
                        return Err(tr!("It has too many faces to show."));
                    }
                    for pair in corners.get(1..).unwrap_or_default().windows(2) {
                        scene.triangles.push(Triangle {
                            corners: [corners[0], pair[0], pair[1]],
                            material: 0,
                            part,
                        });
                    }
                    continue;
                }
                let value = values.next(kind).ok_or_else(short)? as f32;
                let color = if ["uchar", "uint8"].contains(kind) {
                    (value / 255.0).powf(2.2)
                } else {
                    value
                };
                // Scanners have +Z up.
                match *name {
                    "x" => point.at[0] = value,
                    "y" => point.at[2] = -value,
                    "z" => point.at[1] = value,
                    "nx" => point.normal[0] = value,
                    "ny" => point.normal[2] = -value,
                    "nz" => point.normal[1] = value,
                    "red" => point.color[0] = color,
                    "green" => point.color[1] = color,
                    "blue" => point.color[2] = color,
                    _ => {}
                }
            }
            if element == "vertex" {
                points.push(point);
            }
        }
    }
    Ok(scene)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tests::Scratch;

    /// Two boxes as an OBJ file, a metal one on the ground and a clear one on top.
    pub(crate) const BOXES: &str = "mtllib boxes.mtl
v -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nv -1 2 -1\nv 1 2 -1\nv 1 2 1\nv -1 2 1
v -1 3 -1\nv 1 3 -1\nv 1 3 1\nv -1 3 1
o Foot\nusemtl Steel
f 1 2 3 4\nf 8 7 6 5\nf 4 3 7 8\nf 2 1 5 6\nf 3 2 6 7\nf 1 4 8 5
o Lid\nusemtl Glass
f 5 6 7 8\nf 12 11 10 9\nf 8 7 11 12\nf 6 5 9 10\nf 7 6 10 11\nf 5 8 12 9
o Nothing
";
    pub(crate) const BOXES_MTL: &str = "newmtl Steel\nKd 0.5 0.5 0.6\nPm 1.0\nPr 0.25
newmtl Glass\nKd 0.6 0.8 0.9\nd 0.3
";

    pub(crate) fn boxes(scratch: &Scratch) -> std::path::PathBuf {
        let path = scratch.0.join("boxes.obj");
        std::fs::write(&path, BOXES).expect("write");
        std::fs::write(scratch.0.join("boxes.mtl"), BOXES_MTL).expect("write");
        path
    }

    #[test]
    fn an_obj_has_its_parts_and_materials() {
        let scratch = Scratch::new("obj");
        let scene = read(&boxes(&scratch)).expect("a model");
        let names: Vec<&str> = scene.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Foot", "Lid"], "one without faces is left out");
        assert_eq!(
            (scene.low, scene.high),
            ([-1.0, 0.0, -1.0], [1.0, 3.0, 1.0])
        );
        assert_eq!(scene.triangles.len(), 24);
        assert_eq!(scene.parts[1].triangles, 12);
        let [steel, glass] = &scene.materials[..] else {
            panic!("{:?}", scene.materials);
        };
        assert_eq!((steel.metallic, steel.roughness), (1.0, 0.25));
        assert!(glass.is_clear && glass.alpha == 0.3 && !steel.is_clear);
        // The front of the foot, whose normal is worked out from its points.
        assert_eq!(scene.triangles[4].corners[0].normal, [0.0, 0.0, 1.0]);
        std::fs::write(scratch.0.join("bad.obj"), "v 0 0 0\nf 1 2 3").expect("write");
        assert!(read(&scratch.0.join("bad.obj")).is_err());
    }

    /// A triangle in a node that is moved, under one that is mirrored.
    fn gltf_file(uri: &str) -> String {
        format!(
            r#"{{"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"scale":[-2,2,2],"children":[1]}},
                     {{"name":"Fin","mesh":0,"translation":[1,0,0]}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":2}},"indices":1,"material":0}}]}}],
            "materials":[{{"name":"Gold","pbrMetallicRoughness":{{"baseColorFactor":[1,0.8,0.2,1],"roughnessFactor":0.2}},
                "emissiveFactor":[0,0,1],"extensions":{{"KHR_materials_emissive_strength":{{"emissiveStrength":3}}}}}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}},
                         {{"bufferView":2,"componentType":5120,"normalized":true,"count":3,"type":"VEC3"}}],
            "bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}},
                           {{"buffer":0,"byteOffset":44,"byteLength":12,"byteStride":4}}],
            "buffers":[{{"byteLength":56{uri}}}]}}"#
        )
    }

    fn buffer() -> Vec<u8> {
        let points = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let mut data: Vec<u8> = points.iter().flat_map(|v| v.to_le_bytes()).collect();
        data.extend([0u16, 1, 2, 0].iter().flat_map(|v| v.to_le_bytes()));
        data.extend([0, 0, 127, 0].repeat(3));
        data
    }

    #[test]
    fn a_gltf_file_reads_the_same_in_both_forms() {
        let scratch = Scratch::new("gltf");
        let json = gltf_file("");
        let mut glb = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
        for (kind, chunk) in [(b"JSON", json.as_bytes()), (b"BIN\0", &buffer())] {
            glb.extend((chunk.len() as u32).to_le_bytes());
            glb.extend(kind);
            glb.extend(chunk);
        }
        let write = |name: &str, bytes: &[u8]| {
            let path = scratch.0.join(name);
            std::fs::write(&path, bytes).expect("write");
            path
        };
        write("a b.bin", &buffer());
        for path in [
            write("a.glb", &glb),
            write("a.gltf", gltf_file(r#","uri":"a%20b.bin""#).as_bytes()),
        ] {
            let scene = read(&path).expect("a model");
            assert_eq!(scene.parts[0].name, "Fin");
            assert_eq!(
                (scene.low, scene.high),
                ([-4.0, 0.0, 0.0], [-2.0, 2.0, 0.0])
            );
            assert_eq!(scene.triangles[0].corners[1].normal, [0.0, 0.0, 1.0]);
            let gold = &scene.materials[0];
            assert_eq!((gold.metallic, gold.roughness), (1.0, 0.2));
            assert_eq!(gold.glow, [0.0, 0.0, 3.0]);
        }
        let outside = gltf_file(r#","uri":"../a.bin""#);
        assert!(read(&write("b.gltf", outside.as_bytes())).is_err());
        assert!(read(&write("c.glb", &glb[..glb.len() - 9])).is_err());
        assert_eq!(base64("aGkh"), Some(b"hi!".to_vec()));
        assert_eq!(base64("aGk="), Some(b"hi".to_vec()));
    }

    #[test]
    fn a_ply_file_reads_the_same_in_every_form() {
        let scratch = Scratch::new("ply");
        let path = scratch.0.join("a.ply");
        let header = |form: &str| {
            format!(
                "ply\nformat {form} 1.0\nelement vertex 3\nproperty float x\nproperty float y\n\
                 property float z\nproperty uchar red\nelement face 1\n\
                 property list uchar int vertex_indices\nend_header\n"
            )
        };
        let text = header("ascii") + "0 0 5 255\n1 0 5 0\n0 1 5 0\n3 0 1 2\n";
        let mut binary = header("binary_big_endian").into_bytes();
        for (point, red) in [
            ([0f32, 0.0, 5.0], 255),
            ([1.0, 0.0, 5.0], 0),
            ([0.0, 1.0, 5.0], 0),
        ] {
            binary.extend(point.iter().flat_map(|v| v.to_be_bytes()));
            binary.push(red);
        }
        binary.push(3);
        binary.extend([0i32, 1, 2].iter().flat_map(|v| v.to_be_bytes()));
        for bytes in [text.as_bytes(), &binary] {
            std::fs::write(&path, bytes).expect("write");
            let scene = read(&path).expect("a model");
            assert_eq!((scene.low, scene.high), ([0.0, 5.0, -1.0], [1.0, 5.0, 0.0]));
            assert_eq!(scene.triangles[0].corners[0].color, [1.0; 3]);
            assert_eq!(scene.triangles[0].corners[1].color, [0.0, 1.0, 1.0]);
        }
        std::fs::write(&path, &binary[..binary.len() - 2]).expect("write");
        assert!(read(&path).is_err());
    }

    #[test]
    fn an_stl_stands_up() {
        let scratch = Scratch::new("stl");
        let path = scratch.0.join("a.stl");
        let text = "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 5\nvertex 1 0 5\nvertex 0 1 5\nendloop\nendfacet";
        std::fs::write(&path, text).expect("write");
        let scene = read(&path).expect("a model");
        assert_eq!((scene.low, scene.high), ([0.0, 5.0, -1.0], [1.0, 5.0, 0.0]));
        assert_eq!(scene.triangles[0].corners[0].normal, [0.0, 1.0, 0.0]);
    }
}

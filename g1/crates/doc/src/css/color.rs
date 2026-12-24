//! CSS colors: names, hex, `rgb()`, `hsl()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()` and
//! `color-mix()`.

use g1_ui::Color;

use super::{split_top, words};

/// What `text` says as a color; `current` is `currentcolor`.
pub(crate) fn parse(text: &str, current: Color) -> Option<Color> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        return from_hex(hex);
    }
    if let Some((function, arguments)) = text.split_once('(') {
        return function_color(function, arguments.strip_suffix(')')?, current);
    }
    match text.as_str() {
        "transparent" => Some(Color::TRANSPARENT),
        "currentcolor" => Some(current),
        "canvas" | "field" | "window" => Some(Color::WHITE),
        "canvastext" | "fieldtext" | "windowtext" | "buttontext" => Some(Color::BLACK),
        "linktext" => Some(Color::hex(0x0000EE)),
        "graytext" => Some(Color::hex(0x808080)),
        "buttonface" => Some(Color::hex(0xEFEFEF)),
        name => NAMES
            .binary_search_by(|(n, _)| (*n).cmp(name))
            .ok()
            .map(|i| Color::hex(NAMES[i].1)),
    }
}

fn from_hex(hex: &str) -> Option<Color> {
    let digits: Vec<u32> = hex.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    let channel = |i: usize| -> f32 {
        let value = match digits.len() {
            3 | 4 => digits[i] * 17,
            _ => digits[2 * i] * 16 + digits[2 * i + 1],
        };
        value as f32 / 255.0
    };
    match digits.len() {
        3 | 6 => Some(Color::rgb(channel(0), channel(1), channel(2))),
        4 | 8 => Some(Color::rgba(channel(0), channel(1), channel(2), channel(3))),
        _ => None,
    }
}

/// A component: a number, or a percentage of `whole`.
fn component(text: &str, whole: f32) -> Option<f32> {
    if text == "none" {
        return Some(0.0);
    }
    match text.strip_suffix('%') {
        Some(percent) => Some(percent.parse::<f32>().ok()? / 100.0 * whole),
        None => text.parse().ok(),
    }
}

fn angle(text: &str) -> Option<f32> {
    if text == "none" {
        return Some(0.0);
    }
    for (unit, degrees) in [
        ("deg", 1.0),
        ("grad", 0.9),
        ("rad", 180.0 / std::f32::consts::PI),
        ("turn", 360.0),
    ] {
        if let Some(value) = text.strip_suffix(unit) {
            return Some(value.parse::<f32>().ok()? * degrees);
        }
    }
    text.parse().ok()
}

fn function_color(function: &str, arguments: &str, current: Color) -> Option<Color> {
    if function == "color-mix" {
        return mix(arguments, current);
    }
    let spaced = arguments.replace([',', '/'], " ");
    let mut parts = words(&spaced);
    if function == "color" && !parts.is_empty() {
        parts.remove(0);
    }
    if parts.len() < 3 {
        return None;
    }
    let alpha = match parts.get(3) {
        Some(alpha) => component(alpha, 1.0)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    let (x, y, z) = (parts[0], parts[1], parts[2]);
    let [r, g, b] = match function {
        "rgb" | "rgba" => [
            component(x, 255.0)? / 255.0,
            component(y, 255.0)? / 255.0,
            component(z, 255.0)? / 255.0,
        ],
        "color" => [component(x, 1.0)?, component(y, 1.0)?, component(z, 1.0)?],
        "hsl" | "hsla" => {
            let percent = |t: &str| component(t.trim_end_matches('%'), 100.0).map(|v| v / 100.0);
            hsl(angle(x)?, percent(y)?, percent(z)?)
        }
        "hwb" => {
            let percent = |t: &str| component(t.trim_end_matches('%'), 100.0).map(|v| v / 100.0);
            let (white, black) = (percent(y)?, percent(z)?);
            let scale = (white + black).max(1.0);
            hsl(angle(x)?, 1.0, 0.5).map(|c| (c * (1.0 - white - black) + white).max(0.0) / scale)
        }
        "oklab" => oklab(component(x, 1.0)?, component(y, 0.4)?, component(z, 0.4)?),
        "oklch" => {
            let (chroma, hue) = (component(y, 0.4)?, angle(z)?.to_radians());
            oklab(component(x, 1.0)?, chroma * hue.cos(), chroma * hue.sin())
        }
        "lab" => lab(
            component(x, 100.0)?,
            component(y, 125.0)?,
            component(z, 125.0)?,
        ),
        "lch" => {
            let (chroma, hue) = (component(y, 150.0)?, angle(z)?.to_radians());
            lab(component(x, 100.0)?, chroma * hue.cos(), chroma * hue.sin())
        }
        _ => return None,
    };
    let clamp = |v: f32| v.clamp(0.0, 1.0);
    Some(Color::rgba(clamp(r), clamp(g), clamp(b), alpha))
}

fn mix(arguments: &str, current: Color) -> Option<Color> {
    let parts = split_top(arguments, ',');
    let side = |text: &str| -> Option<(Color, Option<f32>)> {
        let mut words = words(text);
        let at = words.iter().position(|w| w.ends_with('%'));
        let share = at.and_then(|at| component(words.remove(at), 1.0));
        Some((parse(words.first()?, current)?, share))
    };
    let (a, first) = side(parts.get(1)?)?;
    let (b, second) = side(parts.get(2)?)?;
    let (first, second) = match (first, second) {
        (None, None) => (0.5, 0.5),
        (Some(first), None) => (first, 1.0 - first),
        (None, Some(second)) => (1.0 - second, second),
        (Some(first), Some(second)) => (first, second),
    };
    let sum = first + second;
    if sum <= 0.0 {
        return None;
    }
    let (first, second) = (first / sum, second / sum);
    let alpha = a.a * first + b.a * second;
    let channel = |x: f32, y: f32| (x * a.a * first + y * b.a * second) / alpha.max(1e-6);
    Some(Color::rgba(
        channel(a.r, b.r),
        channel(a.g, b.g),
        channel(a.b, b.b),
        alpha * sum.min(1.0),
    ))
}

fn hsl(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let (s, l) = (saturation.clamp(0.0, 1.0), lightness.clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n: f32| {
        let k = (n + hue.rem_euclid(360.0) / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

fn encode(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn oklab(l: f32, a: f32, b: f32) -> [f32; 3] {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
    .map(encode)
}

fn lab(l: f32, a: f32, b: f32) -> [f32; 3] {
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let cube = |f: f32| match f.powi(3) {
        c if c > 0.008_856_452 => c,
        _ => (116.0 * f - 16.0) / 903.296_3,
    };
    let (x, y, z) = (cube(fx) * 0.964_22, cube(fy), cube(fz) * 0.825_21);
    [
        3.133_856 * x - 1.616_866_7 * y - 0.490_614_6 * z,
        -0.978_768_4 * x + 1.916_141_5 * y + 0.033_454 * z,
        0.071_945_3 * x - 0.228_991_4 * y + 1.405_242_7 * z,
    ]
    .map(encode)
}

#[rustfmt::skip]
const NAMES: [(&str, u32); 148] = [
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4), ("azure", 0xF0FFFF), ("beige", 0xF5F5DC), ("bisque", 0xFFE4C4),
    ("black", 0x000000), ("blanchedalmond", 0xFFEBCD), ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A), ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00), ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED), ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C), ("cyan", 0x00FFFF), ("darkblue", 0x00008B), ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B), ("darkgray", 0xA9A9A9), ("darkgreen", 0x006400),
    ("darkgrey", 0xA9A9A9), ("darkkhaki", 0xBDB76B), ("darkmagenta", 0x8B008B),
    ("darkolivegreen", 0x556B2F), ("darkorange", 0xFF8C00), ("darkorchid", 0x9932CC),
    ("darkred", 0x8B0000), ("darksalmon", 0xE9967A), ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B), ("darkslategray", 0x2F4F4F), ("darkslategrey", 0x2F4F4F),
    ("darkturquoise", 0x00CED1), ("darkviolet", 0x9400D3), ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF), ("dimgray", 0x696969), ("dimgrey", 0x696969),
    ("dodgerblue", 0x1E90FF), ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22), ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF), ("gold", 0xFFD700), ("goldenrod", 0xDAA520), ("gray", 0x808080),
    ("green", 0x008000), ("greenyellow", 0xADFF2F), ("grey", 0x808080), ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4), ("indianred", 0xCD5C5C), ("indigo", 0x4B0082), ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA), ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00), ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080), ("lightcyan", 0xE0FFFF), ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3), ("lightgreen", 0x90EE90), ("lightgrey", 0xD3D3D3),
    ("lightpink", 0xFFB6C1), ("lightsalmon", 0xFFA07A), ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xB0C4DE), ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00),
    ("limegreen", 0x32CD32), ("linen", 0xFAF0E6), ("magenta", 0xFF00FF), ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA), ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB), ("mediumseagreen", 0x3CB371), ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC), ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD), ("navy", 0x000080), ("oldlace", 0xFDF5E6),
    ("olive", 0x808000), ("olivedrab", 0x6B8E23), ("orange", 0xFFA500), ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6), ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE), ("palevioletred", 0xDB7093), ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9), ("peru", 0xCD853F), ("pink", 0xFFC0CB), ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xFF0000), ("rosybrown", 0xBC8F8F), ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072), ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57), ("seashell", 0xFFF5EE), ("sienna", 0xA0522D), ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB), ("slateblue", 0x6A5ACD), ("slategray", 0x708090),
    ("slategrey", 0x708090), ("snow", 0xFFFAFA), ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4), ("tan", 0xD2B48C), ("teal", 0x008080), ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347), ("turquoise", 0x40E0D0), ("violet", 0xEE82EE), ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF), ("whitesmoke", 0xF5F5F5), ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Option<String> {
        parse(text, Color::hex(0x010203)).map(|c| c.to_hex())
    }

    #[test]
    fn reads_every_notation() {
        for (text, expected) in [
            ("#f80", "#ff8800"),
            ("#FF8800", "#ff8800"),
            ("rgb(255, 136, 0)", "#ff8800"),
            ("rgb(100% 0% 0% / 1)", "#ff0000"),
            ("hsl(120, 100%, 25%)", "#008000"),
            ("hsl(0.5turn 100% 50%)", "#00ffff"),
            ("hwb(0 0% 0%)", "#ff0000"),
            ("rebeccapurple", "#663399"),
            ("currentColor", "#010203"),
            ("color-mix(in srgb, red, blue)", "#800080"),
            ("color-mix(in srgb, white 25%, black)", "#404040"),
        ] {
            assert_eq!(hex(text).as_deref(), Some(expected), "{text}");
        }
        assert_eq!(
            parse("#0008", Color::BLACK).map(|c| c.a > 0.5 && c.a < 0.55),
            Some(true)
        );
        for text in [
            "", "#12", "rgb()", "rgb(1,2)", "nope", "url(x)", "#ééé", "color()",
        ] {
            assert_eq!(hex(text), None, "{text}");
        }
    }

    #[test]
    fn converts_perceptual_colors() {
        let near = |text: &str, expected: u32| {
            let (a, b) = (parse(text, Color::BLACK).expect(text), Color::hex(expected));
            let far = (a.r - b.r)
                .abs()
                .max((a.g - b.g).abs())
                .max((a.b - b.b).abs());
            assert!(far < 0.02, "{text}: {}", a.to_hex());
        };
        near("oklch(0.628 0.2577 29.23)", 0xFF0000);
        near("oklab(1 0 0)", 0xFFFFFF);
        near("lab(54.29 80.81 69.89)", 0xFF0000);
    }

    #[test]
    fn names_are_sorted() {
        assert!(NAMES.windows(2).all(|w| w[0].0 < w[1].0));
    }
}

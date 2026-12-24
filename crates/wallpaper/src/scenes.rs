//! The live scenes: shaders in the theme's colors, so they need no files and follow the owner's
//! theme. Colors are mixed over the theme's canvas, which keeps them right in light themes too.

use g1::ui::{Color, Element, Shader, shader_static};
use g1::uic::ThemeColors;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Aurora,
    Waves,
    Drift,
    Stars,
    Rain,
}

impl Scene {
    pub const ALL: [Scene; 5] = [
        Scene::Aurora,
        Scene::Waves,
        Scene::Drift,
        Scene::Stars,
        Scene::Rain,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Scene::Aurora => "Aurora",
            Scene::Waves => "Waves",
            Scene::Drift => "Drift",
            Scene::Stars => "Stars",
            Scene::Rain => "Rain",
        }
    }

    /// Its name in the config, and of its fragment shader.
    pub fn slug(self) -> &'static str {
        match self {
            Scene::Aurora => "aurora",
            Scene::Waves => "waves",
            Scene::Drift => "drift",
            Scene::Stars => "stars",
            Scene::Rain => "rain",
        }
    }

    pub fn parse(name: &str) -> Option<Scene> {
        Scene::ALL.into_iter().find(|scene| scene.slug() == name)
    }

    /// The scene `seconds` in, filling the size it is given. It draws one still frame, so whoever
    /// shows it decides how often it moves.
    pub fn draw(self, colors: &ThemeColors, seconds: f32) -> Element {
        let tints = [colors.accent, colors.secondary, colors.text];
        frame(self.slug(), seconds, colors.canvas, tints)
    }
}

/// The OLED screen saver `seconds` in: lines of light that wander over black, so most pixels are off
/// and none stays lit. Like [`Scene::draw`], one still frame.
pub fn saver(colors: &ThemeColors, seconds: f32) -> Element {
    let tints = [lit(colors.accent), lit(colors.secondary), Color::BLACK];
    frame("saver", seconds, Color::BLACK, tints)
}

/// `color` bright enough to be seen on black, which the accent of a light theme may not be.
fn lit(color: Color) -> Color {
    const LEAST: f32 = 0.7;
    let top = color.r.max(color.g).max(color.b);
    if top >= LEAST {
        color
    } else if top < 0.05 {
        Color::rgb(LEAST, LEAST, LEAST)
    } else {
        let by = LEAST / top;
        Color::rgb(color.r * by, color.g * by, color.b * by)
    }
}

fn frame(fragment: &'static str, seconds: f32, canvas: Color, tints: [Color; 3]) -> Element {
    let pack = |color: Color| {
        let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
        part(color.r) + part(color.g) * 256.0 + part(color.b) * 65536.0
    };
    let [a, b, c] = tints.map(pack);
    shader_static(
        Shader::register(&SCENES, "vs", fragment),
        [seconds, pack(canvas), 0.0, 0.0],
        [a, b, c, 0.0],
    )
}

g1::gpu::shader! {
    static SCENES;

    struct Params {
        viewport: vec2,
        size: vec2,
        rect: vec4,
        time: f32,
        corner_radius: f32,
        opacity: f32,
        srgb: f32,
        p0: vec4,
        p1: vec4,
    }

    #[push] static u: Params;

    struct Varyings {
        #[builtin(position)] pos: vec4,
        #[location(0)] uv: vec2,
    }

    fn unpack(c: f32) -> vec3 {
        let b = floor(c / 65536.0);
        let g = floor((c - b * 65536.0) / 256.0);
        let r = c - b * 65536.0 - g * 256.0;
        vec3(r, g, b) / 255.0
    }

    fn hash(p: vec2) -> f32 {
        let q = fract(vec3(p.x, p.y, p.x) * 0.1031);
        let d = dot(q, vec3(q.y, q.z, q.x) + vec3(33.33));
        // Folded, since where `fract` wraps, rounding would tear cells that share a corner apart.
        abs(fract((q.x + q.y + d * 2.0) * (q.z + d)) * 2.0 - 1.0)
    }

    fn noise(p: vec2) -> f32 {
        let i = floor(p);
        let f = fract(p);
        let s = f * f * (vec2(3.0) - f * 2.0);
        let top = mix(hash(i), hash(i + vec2(1.0, 0.0)), s.x);
        let low = mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), s.x);
        mix(top, low, s.y)
    }

    fn clouds(p: vec2) -> f32 {
        noise(p) * 0.55 + noise(p * 2.03 + vec2(17.0)) * 0.3 + noise(p * 4.1 + vec2(5.0)) * 0.15
    }

    fn box_distance(p: vec2, half: vec2, r: f32) -> f32 {
        let q = abs(p) - half + vec2(r);
        length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r
    }

    fn finish(color: vec3, uv: vec2) -> vec4 {
        // A little noise hides the steps between nearly equal colors.
        let grain = (hash(uv * u.rect.zw) - 0.5) / 255.0;
        let mut rgb = clamp(color + vec3(grain), vec3(0.0), vec3(1.0));
        if u.srgb > 0.5 {
            rgb = vec3(pow(rgb.x, 2.2), pow(rgb.y, 2.2), pow(rgb.z, 2.2));
        }
        let half = u.size * 0.5;
        let d = box_distance(uv * u.size - half, half, u.corner_radius);
        vec4(rgb, u.opacity * clamp(0.5 - d, 0.0, 1.0))
    }

    #[vertex]
    fn vs() -> Varyings {
        let i = vertex_index() % 6;
        let uv = vec2(
            select(i == 1 || i == 4 || i == 5, 1.0, 0.0),
            select(i == 2 || i == 3 || i == 5, 1.0, 0.0),
        );
        let p = u.rect.xy + u.rect.zw * uv;
        Varyings {
            pos: vec4(p / u.viewport * 2.0 - vec2(1.0), 0.0, 1.0),
            uv: uv,
        }
    }

    #[fragment]
    fn aurora(v: Varyings) -> vec4 {
        let t = u.p0.x;
        let aspect = u.size.x / max(u.size.y, 1.0);
        let x = v.uv.x * aspect;
        let mut color = unpack(u.p0.y);
        for i in 0..3 {
            let n = i as f32;
            let bend = clouds(vec2(x * 1.3 + n * 7.0 - t * 0.03, t * 0.05 + n * 3.0));
            let foot = 0.38 + n * 0.13 + (bend - 0.5) * 0.55;
            let rays = 0.55 + 0.45 * noise(vec2(x * 16.0 + bend * 9.0 + n * 31.0, t * 0.22));
            // It ends sharply below and fades out above.
            let above = foot - v.uv.y;
            let light = smoothstep(-0.03, 0.02, above) * exp(-max(above, 0.0) * (4.2 - n * 0.7));
            let tint = mix(unpack(u.p1.x), unpack(u.p1.y), saturate(above * 2.2 + n * 0.25));
            color = mix(color, tint, saturate(light * rays * (0.62 - n * 0.12)));
        }
        finish(color, v.uv)
    }

    #[fragment]
    fn waves(v: Varyings) -> vec4 {
        let t = u.p0.x;
        let aspect = u.size.x / max(u.size.y, 1.0);
        let x = v.uv.x * aspect;
        let canvas = unpack(u.p0.y);
        let mut color = mix(canvas, unpack(u.p1.x), (1.0 - v.uv.y) * 0.12);
        for i in 0..6 {
            let n = i as f32;
            let swell = sin(x * (1.5 + n * 0.23) + t * (0.16 + n * 0.035) + n * 1.9) * 0.05
                + sin(x * (3.1 - n * 0.2) - t * 0.11 + n * 4.0) * 0.022;
            let line = 0.36 + n * 0.11 + swell;
            let edge = 1.5 / max(u.rect.w, 1.0);
            let inside = smoothstep(line - edge, line + edge, v.uv.y);
            let tint = mix(unpack(u.p1.y), unpack(u.p1.x), n / 5.0);
            let depth = saturate((v.uv.y - line) * 2.6);
            color = mix(color, mix(tint, canvas, 0.3 + depth * 0.6), inside * 0.62);
        }
        finish(color, v.uv)
    }

    #[fragment]
    fn drift(v: Varyings) -> vec4 {
        let t = u.p0.x * 0.06;
        let aspect = u.size.x / max(u.size.y, 1.0);
        let p = vec2(v.uv.x * aspect, v.uv.y);
        let bend = vec2(clouds(p * 1.2 + vec2(t, 0.0)), clouds(p * 1.2 + vec2(9.0, -t)));
        let field = clouds(p * 0.9 + bend * 1.6 + vec2(0.0, t * 0.7));
        let other = clouds(p * 1.1 - bend * 1.2 + vec2(t * 0.5, 21.0));
        let mut color = unpack(u.p0.y);
        color = mix(color, unpack(u.p1.x), smoothstep(0.42, 0.82, field) * 0.75);
        color = mix(color, unpack(u.p1.y), smoothstep(0.5, 0.85, other) * 0.6);
        finish(color, v.uv)
    }

    #[fragment]
    fn stars(v: Varyings) -> vec4 {
        let t = u.p0.x;
        let aspect = u.size.x / max(u.size.y, 1.0);
        let p = vec2(v.uv.x * aspect, v.uv.y);
        let canvas = unpack(u.p0.y);
        let haze = clouds(p * 1.4 + vec2(t * 0.004, 3.0)) * clouds(p * 2.3 + vec2(8.0));
        let tint = mix(unpack(u.p1.x), unpack(u.p1.y), clouds(p * 0.8));
        let mut color = mix(canvas, tint, saturate(haze * 1.5 - 0.25) * 0.55);
        for i in 0..3 {
            let n = i as f32;
            let q = p * (15.0 + n * 13.0) + vec2(t * (0.09 - n * 0.022), n * 40.0);
            let cell = floor(q);
            let seed = hash(cell + vec2(n * 57.0));
            let spot = vec2(0.2) + vec2(hash(cell + vec2(3.1)), hash(cell + vec2(7.7))) * 0.6;
            let d = length(fract(q) - spot);
            let size = 0.03 + 0.05 * hash(cell + vec2(11.3));
            let blink = 0.65 + 0.35 * sin(t * (0.5 + seed * 1.4) + seed * 60.0);
            let light = exp(-d * d / (size * size)) * blink * step(0.55, seed);
            color = mix(color, unpack(u.p1.z), saturate(light));
        }
        finish(color, v.uv)
    }

    #[fragment]
    fn rain(v: Varyings) -> vec4 {
        let t = u.p0.x;
        let aspect = u.size.x / max(u.size.y, 1.0);
        let p = vec2(v.uv.x * aspect, v.uv.y);
        let canvas = unpack(u.p0.y);
        // Blurred lights behind the drops.
        let glow = clouds(p * 1.7 + vec2(t * 0.012, 0.0));
        let tint = mix(unpack(u.p1.x), unpack(u.p1.y), clouds(p * 1.1 + vec2(30.0)));
        let mut color = mix(canvas, tint, smoothstep(0.35, 0.95, glow) * (0.25 + v.uv.y * 0.4));
        for i in 0..4 {
            let n = i as f32;
            let columns = 46.0 + n * 34.0;
            let slant = p.x + v.uv.y * 0.05;
            let lane = floor(slant * columns);
            let seed = hash(vec2(lane, n * 19.0));
            let y = v.uv.y * (1.3 + n * 0.5) - t * (0.75 + seed * 0.35) * (1.0 - n * 0.13);
            let drop = floor(y + seed * 9.0);
            let along = fract(y + seed * 9.0);
            let there = step(0.62, hash(vec2(lane + n * 7.0, drop)));
            let across = abs(fract(slant * columns) - 0.5) * 2.0;
            let tail = smoothstep(0.72, 0.99, along) * (1.0 - smoothstep(0.99, 1.0, along));
            let light = there * tail * (1.0 - smoothstep(0.1, 0.5, across));
            color = mix(color, unpack(u.p1.z), light * (0.34 - n * 0.06));
        }
        finish(color, v.uv)
    }

    #[fragment]
    fn saver(v: Varyings) -> vec4 {
        let t = u.p0.x;
        let aspect = u.size.x / max(u.size.y, 1.0);
        let x = v.uv.x * aspect;
        let mut color = unpack(u.p0.y);
        // All lines wander over the whole height together.
        let home = 0.5 + 0.34 * sin(t * 0.041);
        for i in 0..6 {
            let n = i as f32;
            let line = home
                + sin(x * (1.2 + n * 0.09) + t * (0.13 + n * 0.011) + n * 0.45) * (0.1 + n * 0.018)
                + sin(x * 2.6 - t * 0.09 + n * 0.3) * 0.045;
            let d = abs(v.uv.y - line);
            let light = exp(-d * d * 250000.0) * 0.75 + exp(-d * 48.0) * 0.16;
            // Dark gaps travel along each line.
            let gap = smoothstep(0.25, 0.75, noise(vec2(x * 1.3 - t * 0.12 + n * 7.0, n * 11.0 + t * 0.04)));
            let tint = mix(unpack(u.p1.x), unpack(u.p1.y), 0.5 + 0.5 * sin(x * 0.9 + t * 0.07 + n * 0.7));
            color = color + tint * (light * gap);
        }
        finish(color, v.uv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scene_has_a_shader_of_its_name() {
        for scene in Scene::ALL {
            assert_eq!(Scene::parse(scene.slug()), Some(scene));
            assert!(
                SCENES.entries.iter().any(|e| e.name == scene.slug()),
                "{scene:?}"
            );
        }
        assert_eq!(Scene::parse("vs"), None);
        assert!(SCENES.entries.iter().any(|e| e.name == "saver"));
    }

    #[test]
    fn the_saver_keeps_the_hue_of_a_dark_accent_and_shows_it_on_black() {
        let bright = Color::rgb(0.2, 0.9, 0.4);
        assert_eq!(lit(bright), bright);
        let navy = lit(Color::rgb(0.0, 0.1, 0.35));
        assert!((navy.b - 0.7).abs() < 0.001 && (navy.g - 0.2).abs() < 0.001 && navy.r == 0.0);
        let gray = lit(Color::BLACK);
        assert!(gray.r == gray.g && gray.g == gray.b && gray.r > 0.6);
    }
}

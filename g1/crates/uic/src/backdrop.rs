//! Procedural GPU canvas backgrounds matching the HTML gallery for each theme material:
//! Glass (coastal mountain & sea landscape), Fluent (radial mica glows), Terminal (CRT scanlines),
//! Blueprint (16px/80px drafting grid), Game (diagonal stripes + glow), and Pixel (checkerboard).

use g1_ui::{Element, Shader, ShaderParams, shader_static};

use crate::theme::{Material, UicTheme};

g1_gpu::shader! {
    static THEME_BACKDROP;

    struct Params {
        viewport: vec2,
        size: vec2,
        rect: vec4,
        time: f32,
        corner_radius: f32,
        opacity: f32,
        srgb: f32,
        // p0: (kind, dark, accent_r, accent_g)
        p0: vec4,
        // p1: (accent_b, canvas_r, canvas_g, canvas_b)
        p1: vec4,
    }

    #[push] static u: Params;

    struct Varyings {
        #[builtin(position)] pos: vec4,
        #[location(0)] uv: vec2,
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

    fn to_out(c: vec3, srgb: f32) -> vec3 {
        if srgb > 0.5 {
            vec3(pow(c.x, 2.2), pow(c.y, 2.2), pow(c.z, 2.2))
        } else {
            c
        }
    }

    fn hash2(p: vec2) -> f32 {
        let h = dot(p, vec2(127.1, 311.7));
        fract(sin(h) * 43758.5453)
    }

    fn fmod(a: f32, b: f32) -> f32 {
        a - b * floor(a / b)
    }

    #[fragment]
    fn fs(v: Varyings) -> vec4 {
        let uv = v.uv;
        let px = uv * u.size;
        let kind = u.p0.x;
        let dark = u.p0.y > 0.5;
        let accent = vec3(u.p0.z, u.p0.w, u.p1.x);
        let canvas = vec3(u.p1.y, u.p1.z, u.p1.w);

        // 1: Glass coastal landscape (matches gallery.html #landscape)
        if kind < 1.5 {
            let sky_top = select(dark, vec3(0.035, 0.094, 0.196), vec3(0.412, 0.600, 0.745));
            let cloud = select(dark, vec3(0.722, 0.549, 0.565), vec3(1.000, 0.902, 0.800));
            let far_col = select(dark, vec3(0.392, 0.392, 0.486), vec3(0.592, 0.663, 0.710));
            let mid_col = select(dark, vec3(0.224, 0.278, 0.380), vec3(0.376, 0.498, 0.588));
            let near_col = select(dark, vec3(0.090, 0.184, 0.278), vec3(0.196, 0.318, 0.416));
            let shore_col = select(dark, vec3(0.031, 0.098, 0.157), vec3(0.086, 0.212, 0.275));
            let sea_col = select(dark, vec3(0.286, 0.396, 0.514), vec3(0.529, 0.714, 0.784));
            let deep_col = select(dark, vec3(0.047, 0.137, 0.220), vec3(0.259, 0.443, 0.510));
            let glint = select(dark, vec3(0.937, 0.678, 0.580), vec3(1.000, 0.875, 0.725));

            let mut col = mix(sky_top, cloud, clamp(uv.y / 0.57, 0.0, 1.0));

            let hd = vec2((uv.x - 0.757) / 0.42, (uv.y - 0.46) / 0.42);
            let haze = clamp(1.0 - length(hd), 0.0, 1.0);
            col = mix(col, glint, haze * haze * 0.80);

            let y_far = 0.34 + 0.055 * sin(uv.x * 5.2 + 0.4) + 0.025 * cos(uv.x * 11.0);
            if uv.y > y_far {
                col = mix(col, far_col, clamp((uv.y - y_far) * 300.0, 0.0, 1.0));
            }
            let y_mid = 0.40 + 0.07 * sin(uv.x * 4.4 + 2.3) + 0.03 * sin(uv.x * 9.5);
            if uv.y > y_mid {
                col = mix(col, mid_col, clamp((uv.y - y_mid) * 300.0, 0.0, 1.0));
            }

            if uv.y > 0.528 {
                let wt = clamp((uv.y - 0.528) / 0.472 + uv.x * 0.06, 0.0, 1.0);
                let mut water = mix(sea_col, deep_col, wt);
                let wd = vec2((uv.x - 0.67) / 0.40, (uv.y - 0.555) / 0.16);
                let wh = clamp(1.0 - length(wd), 0.0, 1.0);
                water = mix(water, glint, wh * wh * 0.55);
                col = water;
            }

            let y_near_l = 0.21 + 0.34 * smoothstep(0.0, 0.53, uv.x);
            let y_near_r = 0.41 + 0.16 * smoothstep(1.0, 0.72, uv.x);
            let y_near = min(y_near_l, y_near_r);
            if uv.y > y_near && uv.y < 0.60 {
                let edge_l = smoothstep(0.55, 0.42, uv.x);
                let edge_r = smoothstep(0.70, 0.80, uv.x);
                let mask = max(edge_l, edge_r);
                col = mix(col, near_col, mask * clamp((uv.y - y_near) * 260.0, 0.0, 1.0));
            }

            let y_shore_l = 0.74 + 0.24 * smoothstep(0.0, 0.48, uv.x);
            let y_shore_r = 0.76 + 0.22 * smoothstep(1.0, 0.58, uv.x);
            if uv.y > y_shore_l || uv.y > y_shore_r {
                col = shore_col;
            }

            let grain = (hash2(floor(px)) - 0.5) * 0.045;
            col = clamp(col + vec3(grain), vec3(0.0), vec3(1.0));
            return vec4(to_out(col, u.srgb), 1.0);
        }

        // 2: Fluent radial mica glows
        if kind < 2.5 {
            let mut col = canvas;
            let d1 = vec2((uv.x - 0.75) / 0.58, (uv.y - 0.82) / 0.52);
            let d2 = vec2((uv.x - 0.10) / 0.56, (uv.y - 0.12) / 0.50);
            let g1v = clamp(1.0 - length(d1), 0.0, 1.0);
            let g2v = clamp(1.0 - length(d2), 0.0, 1.0);
            let c2 = vec3(0.62, 0.51, 0.92);
            col = mix(col, accent, g1v * g1v * 0.22);
            col = mix(col, c2, g2v * g2v * 0.14);
            return vec4(to_out(col, u.srgb), 1.0);
        }

        // 3: Terminal CRT scanlines
        if kind < 3.5 {
            let line = step(2.0, fmod(px.y, 3.0));
            let col = mix(canvas * 0.94, canvas, line);
            return vec4(to_out(col, u.srgb), 1.0);
        }

        // 4: Blueprint 16px minor / 80px major drafting grid
        if kind < 4.5 {
            let mx = step(fmod(px.x, 16.0), 1.0);
            let my = step(fmod(px.y, 16.0), 1.0);
            let ax = step(fmod(px.x, 80.0), 1.0);
            let ay = step(fmod(px.y, 80.0), 1.0);
            let minor = max(mx, my);
            let major = max(ax, ay);
            let line_col = select(dark, vec3(0.85, 0.92, 1.0), vec3(0.08, 0.18, 0.36));
            let mut col = mix(canvas, line_col, minor * 0.10);
            col = mix(col, line_col, major * 0.14);
            return vec4(to_out(col, u.srgb), 1.0);
        }

        // 5: Game diagonal 120-deg stripes + radial glow
        if kind < 5.5 {
            let diag = fmod(px.x * 0.866 + px.y * 0.5, 60.0);
            let stripe = step(diag, 1.2);
            let d = vec2((uv.x - 0.15) / 0.65, (uv.y - 0.50) / 0.65);
            let glow = clamp(1.0 - length(d), 0.0, 1.0);
            let mut col = mix(canvas, accent, glow * glow * 0.22);
            col = mix(col, accent, stripe * 0.08);
            return vec4(to_out(col, u.srgb), 1.0);
        }

        // 7: Blueprint hatching in the accent, 2px on and 2px off at 45 degrees
        if kind > 6.5 {
            let on = step(fmod((px.x + px.y) * 0.7071, 4.0), 2.0);
            return vec4(to_out(accent, u.srgb), on);
        }

        // 6: Pixel 32x32 subtle checkerboard
        let cx = floor(px.x / 32.0);
        let cy = floor(px.y / 32.0);
        let chk = fmod(cx + cy, 2.0);
        let col = mix(canvas, canvas * 0.96 + vec3(0.015), chk);
        vec4(to_out(col, u.srgb), 1.0)
    }
}

/// `THEME_BACKDROP`'s fragment shader, for the software renderer.
// The colors and angles are the shader's literals, some of them near named constants.
#[allow(clippy::approx_constant)]
fn backdrop_pixel(u: &ShaderParams, uv: [f32; 2]) -> [f32; 4] {
    type Rgb = [f32; 3];
    fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    }
    fn unit(x: f32) -> f32 {
        x.clamp(0.0, 1.0)
    }
    fn smooth(a: f32, b: f32, x: f32) -> f32 {
        let t = unit((x - a) / (b - a));
        t * t * (3.0 - 2.0 * t)
    }
    fn glow(uv: [f32; 2], at: [f32; 2], radius: [f32; 2]) -> f32 {
        let (dx, dy) = ((uv[0] - at[0]) / radius[0], (uv[1] - at[1]) / radius[1]);
        unit(1.0 - dx.hypot(dy))
    }
    let [x, y] = uv;
    let px = [x * u.size[0], y * u.size[1]];
    let [kind, dark, ar, ag] = u.p0;
    let [ab, cr, cg, cb] = u.p1;
    let (accent, canvas) = ([ar, ag, ab], [cr, cg, cb]);
    let pick = |light: Rgb, darkened: Rgb| if dark > 0.5 { darkened } else { light };
    let opaque = |c: Rgb| [c[0], c[1], c[2], 1.0];

    if kind < 1.5 {
        let sky = pick([0.412, 0.600, 0.745], [0.035, 0.094, 0.196]);
        let cloud = pick([1.000, 0.902, 0.800], [0.722, 0.549, 0.565]);
        let far = pick([0.592, 0.663, 0.710], [0.392, 0.392, 0.486]);
        let mid = pick([0.376, 0.498, 0.588], [0.224, 0.278, 0.380]);
        let near = pick([0.196, 0.318, 0.416], [0.090, 0.184, 0.278]);
        let shore = pick([0.086, 0.212, 0.275], [0.031, 0.098, 0.157]);
        let sea = pick([0.529, 0.714, 0.784], [0.286, 0.396, 0.514]);
        let deep = pick([0.259, 0.443, 0.510], [0.047, 0.137, 0.220]);
        let glint = pick([1.000, 0.875, 0.725], [0.937, 0.678, 0.580]);
        let mut col = mix(sky, cloud, unit(y / 0.57));
        let haze = glow(uv, [0.757, 0.46], [0.42, 0.42]);
        col = mix(col, glint, haze * haze * 0.80);
        let y_far = 0.34 + 0.055 * (x * 5.2 + 0.4).sin() + 0.025 * (x * 11.0).cos();
        if y > y_far {
            col = mix(col, far, unit((y - y_far) * 300.0));
        }
        let y_mid = 0.40 + 0.07 * (x * 4.4 + 2.3).sin() + 0.03 * (x * 9.5).sin();
        if y > y_mid {
            col = mix(col, mid, unit((y - y_mid) * 300.0));
        }
        if y > 0.528 {
            let wt = unit((y - 0.528) / 0.472 + x * 0.06);
            let shine = glow(uv, [0.67, 0.555], [0.40, 0.16]);
            col = mix(mix(sea, deep, wt), glint, shine * shine * 0.55);
        }
        let y_near = (0.21 + 0.34 * smooth(0.0, 0.53, x)).min(0.41 + 0.16 * smooth(1.0, 0.72, x));
        if y > y_near && y < 0.60 {
            let mask = smooth(0.55, 0.42, x).max(smooth(0.70, 0.80, x));
            col = mix(col, near, mask * unit((y - y_near) * 260.0));
        }
        if y > 0.74 + 0.24 * smooth(0.0, 0.48, x) || y > 0.76 + 0.22 * smooth(1.0, 0.58, x) {
            col = shore;
        }
        let h = (px[0].floor() * 127.1 + px[1].floor() * 311.7).sin() * 43758.547;
        let grain = (h - h.floor() - 0.5) * 0.045;
        return opaque(col.map(|c| unit(c + grain)));
    }
    if kind < 2.5 {
        let a = glow(uv, [0.75, 0.82], [0.58, 0.52]);
        let b = glow(uv, [0.10, 0.12], [0.56, 0.50]);
        let col = mix(canvas, accent, a * a * 0.22);
        return opaque(mix(col, [0.62, 0.51, 0.92], b * b * 0.14));
    }
    if kind < 3.5 {
        let shade = if px[1].rem_euclid(3.0) >= 2.0 {
            1.0
        } else {
            0.94
        };
        return opaque(canvas.map(|c| c * shade));
    }
    let step = |edge: f32, v: f32| -> f32 { if v >= edge { 1.0 } else { 0.0 } };
    let line = |v: f32, every: f32| step(v.rem_euclid(every), 1.0);
    if kind < 4.5 {
        let minor = line(px[0], 16.0).max(line(px[1], 16.0));
        let major = line(px[0], 80.0).max(line(px[1], 80.0));
        let ink = pick([0.08, 0.18, 0.36], [0.85, 0.92, 1.0]);
        return opaque(mix(mix(canvas, ink, minor * 0.10), ink, major * 0.14));
    }
    if kind < 5.5 {
        let diag = (px[0] * 0.866 + px[1] * 0.5).rem_euclid(60.0);
        let stripe = if diag <= 1.2 { 1.0 } else { 0.0 };
        let shine = glow(uv, [0.15, 0.50], [0.65, 0.65]);
        let col = mix(canvas, accent, shine * shine * 0.22);
        return opaque(mix(col, accent, stripe * 0.08));
    }
    if kind > 6.5 {
        let on = if ((px[0] + px[1]) * 0.707_1).rem_euclid(4.0) <= 2.0 {
            1.0
        } else {
            0.0
        };
        return [accent[0], accent[1], accent[2], on];
    }
    let check = ((px[0] / 32.0).floor() + (px[1] / 32.0).floor()).rem_euclid(2.0);
    opaque(mix(canvas, canvas.map(|c| c * 0.96 + 0.015), check))
}

fn backdrop_shader() -> Shader {
    Shader::register(&THEME_BACKDROP, "vs", "fs").with_software(backdrop_pixel)
}

/// A full-size hatched fill in the theme's accent.
pub(crate) fn hatching(theme: &UicTheme) -> Element {
    let a = theme.palette.accent;
    let handle = backdrop_shader();
    shader_static(handle, [7.0, 0.0, a.r, a.g], [a.b, 0.0, 0.0, 0.0])
        .absolute(0.0, 0.0)
        .full_size()
}

/// Returns a full-size static backdrop shader element when `theme` asks for its patterned or
/// landscape canvas.
pub fn theme_backdrop(theme: &UicTheme) -> Option<Element> {
    let kind = match theme.style.material {
        Material::Glass => 1.0,
        Material::Fluent => 2.0,
        Material::Terminal => 3.0,
        Material::Blueprint => 4.0,
        Material::Game => 5.0,
        Material::Pixel => 6.0,
        _ => return None,
    };
    let dark = if theme.mode.is_dark() { 1.0 } else { 0.0 };
    let a = theme.palette.accent;
    let c = theme.palette.canvas;
    let handle = backdrop_shader();
    Some(
        shader_static(handle, [kind, dark, a.r, a.g], [a.b, c.r, c.g, c.b])
            .absolute(0.0, 0.0)
            .full_size(),
    )
}

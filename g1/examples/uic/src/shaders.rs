//! Custom GPU shader used on the Shaders documentation page.

use g1::ui::Shader;

g1::gpu::shader! {
    static DOCS_SHADERS;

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

    fn rounded_box(p: vec2, half: vec2, r: f32) -> f32 {
        let q = abs(p) - half + vec2(r);
        length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r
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
    fn geist_glow(v: Varyings) -> vec4 {
        let uv = v.uv;
        let t = u.time;
        let intensity = clamp(u.p0.x, 0.15, 1.0);
        let aspect = u.size.x / max(u.size.y, 1.0);

        let mut r = 0.045;
        let mut g = 0.047;
        let mut b = 0.058;

        let c1 = vec2(0.32 + 0.18 * sin(t * 0.7), 0.45 + 0.14 * cos(t * 0.5));
        let c2 = vec2(0.72 + 0.14 * cos(t * 0.6), 0.55 + 0.16 * sin(t * 0.8));

        let d1 = vec2((uv.x - c1.x) * aspect, uv.y - c1.y);
        let d2 = vec2((uv.x - c2.x) * aspect, uv.y - c2.y);

        let g1_val = exp(-3.8 * (d1.x * d1.x + d1.y * d1.y)) * intensity;
        let g2_val = exp(-4.5 * (d2.x * d2.x + d2.y * d2.y)) * intensity;

        r += g1_val * 0.32 + g2_val * 0.22;
        g += g1_val * 0.36 + g2_val * 0.16;
        b += g1_val * 0.78 + g2_val * 0.56;

        let sx = uv.x * 16.0;
        let sy = uv.y * 8.0;
        let gx = abs((sx - floor(sx)) - 0.5);
        let gy = abs((sy - floor(sy)) - 0.5);
        let grid = (1.0 - smoothstep(0.0, 0.04, gx)) + (1.0 - smoothstep(0.0, 0.04, gy));
        let line_alpha = clamp(grid, 0.0, 1.0) * 0.045;
        r += line_alpha;
        g += line_alpha;
        b += line_alpha * 1.15;

        let mut rgb = vec3(clamp(r, 0.0, 1.0), clamp(g, 0.0, 1.0), clamp(b, 0.0, 1.0));
        if u.srgb > 0.5 {
            rgb = vec3(pow(rgb.x, 2.2), pow(rgb.y, 2.2), pow(rgb.z, 2.2));
        }

        let half = u.size * 0.5;
        let local = uv * u.size - half;
        let d = rounded_box(local, half, u.corner_radius);
        let cov = clamp(0.5 - d, 0.0, 1.0);
        vec4(rgb, u.opacity * cov)
    }
}

pub(crate) fn geist_glow() -> Shader {
    Shader::register(&DOCS_SHADERS, "vs", "geist_glow")
}

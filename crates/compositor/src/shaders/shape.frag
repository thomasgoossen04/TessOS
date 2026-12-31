precision highp float;
uniform vec2 size;
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// The middle and half the size of a rounded rectangle, in pixels of the target.
uniform vec4 clip;
uniform float radius;
// Of the ring around it, or 0 to fill it.
uniform float ring;
// How far a shadow reaches, or 0 for none.
uniform float shadow;
// How far a glow reaches inward from the edge, or 0 for none.
uniform float glow;
// How fast a shadow or a glow fades, or 0 for a shadow that doesn't.
uniform float power;
// What casts the shadow, like `clip`.
uniform vec4 cast;
uniform vec4 from;
uniform vec4 to;
// Where the second color is, from the middle.
uniform vec2 toward;

float edge(vec2 half_size, float r) {
    vec2 q = abs(gl_FragCoord.xy - clip.xy) - half_size + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

void main() {
    float inside = clamp(0.5 - edge(clip.zw, radius), 0.0, 1.0);
    if (shadow > 0.0) {
        vec2 q = abs(gl_FragCoord.xy - cast.xy) - cast.zw + radius;
        float away = min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
        float far = clamp(1.0 - away / shadow, 0.0, 1.0);
        float fade = power > 0.0 ? pow(far, power) : step(0.001, far);
        gl_FragColor = from * alpha * fade * (1.0 - inside);
        return;
    }
    float part = inside;
    if (glow > 0.0) {
        part *= pow(clamp(1.0 + edge(clip.zw, radius) / glow, 0.0, 1.0), power);
    }
    if (ring > 0.0) {
        float outer = radius > 0.0 ? radius + ring : 0.0;
        part = clamp(0.5 - edge(clip.zw + ring, outer), 0.0, 1.0) - inside;
    }
    float along = dot(gl_FragCoord.xy - clip.xy, toward) / max(dot(toward, toward), 0.0001);
    gl_FragColor = mix(from, to, clamp(along * 0.5 + 0.5, 0.0, 1.0)) * alpha * part;
}

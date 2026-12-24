//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// What is behind, blurred, at half its size.
uniform sampler2D behind;
// Where it starts in the target, and one over its full size.
uniform vec4 area;
uniform float spread;
uniform float noise;
uniform float brightness;
// Only where `tex` is less transparent than this. Below 0 everywhere.
uniform float threshold;
uniform vec4 clip;
uniform float radius;

float hash(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

void main() {
    float mask = texture2D(tex, v_coords).a;
#if defined(NO_ALPHA)
    mask = 1.0;
#endif
    if (threshold >= 0.0 && mask <= threshold)
        discard;
    vec2 uv = (gl_FragCoord.xy - area.xy) * area.zw;
    vec2 h = area.zw * 0.5 * spread;
    vec3 sum = texture2D(behind, uv + vec2(-h.x * 2.0, 0.0)).rgb;
    sum += texture2D(behind, uv + vec2(0.0, h.y * 2.0)).rgb;
    sum += texture2D(behind, uv + vec2(h.x * 2.0, 0.0)).rgb;
    sum += texture2D(behind, uv + vec2(0.0, -h.y * 2.0)).rgb;
    sum += texture2D(behind, uv + vec2(-h.x, h.y)).rgb * 2.0;
    sum += texture2D(behind, uv + h).rgb * 2.0;
    sum += texture2D(behind, uv + vec2(h.x, -h.y)).rgb * 2.0;
    sum += texture2D(behind, uv - h).rgb * 2.0;
    vec3 color = sum / 12.0 + (hash(gl_FragCoord.xy) - 0.5) * noise;
    vec2 q = abs(gl_FragCoord.xy - clip.xy) - clip.zw + radius;
    float d = min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
    gl_FragColor = vec4(clamp(color * min(brightness, 1.0), 0.0, 1.0), 1.0) * alpha * clamp(0.5 - d, 0.0, 1.0);
}

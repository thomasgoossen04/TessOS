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

// The middle and half the size of the rounded rectangle to stay inside, in pixels of the target.
uniform vec4 clip;
uniform float radius;

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color.a = 1.0;
#endif
    vec2 q = abs(gl_FragCoord.xy - clip.xy) - clip.zw + radius;
    float d = min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
    gl_FragColor = color * alpha * clamp(0.5 - d, 0.0, 1.0);
}

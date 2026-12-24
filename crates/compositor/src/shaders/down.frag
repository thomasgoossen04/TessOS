#version 300 es
precision highp float;
in vec2 uv;
out vec4 color;
uniform sampler2D tex;
uniform vec2 pixel;
uniform float spread;
uniform float contrast;
uniform float vibrancy;

vec3 gain(vec3 x, float k) {
    vec3 t = step(0.5, x);
    vec3 a = 0.5 * pow(2.0 * mix(x, 1.0 - x, t), vec3(k));
    return mix(a, 1.0 - a, t);
}

void main() {
    vec2 h = pixel * spread;
    vec3 sum = texture(tex, uv).rgb * 4.0;
    sum += texture(tex, uv - h).rgb;
    sum += texture(tex, uv + h).rgb;
    sum += texture(tex, uv + vec2(h.x, -h.y)).rgb;
    sum += texture(tex, uv - vec2(h.x, -h.y)).rgb;
    sum = gain(sum / 8.0, contrast);
    float light = dot(sum, vec3(0.299, 0.587, 0.114));
    color = vec4(clamp(mix(vec3(light), sum, 1.0 + vibrancy), 0.0, 1.0), 1.0);
}

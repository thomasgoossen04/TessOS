#version 300 es
precision highp float;
in vec2 uv;
out vec4 color;
uniform sampler2D tex;
uniform vec2 pixel;
uniform float spread;

void main() {
    vec2 h = pixel * spread;
    vec3 sum = texture(tex, uv + vec2(-h.x * 2.0, 0.0)).rgb;
    sum += texture(tex, uv + vec2(0.0, h.y * 2.0)).rgb;
    sum += texture(tex, uv + vec2(h.x * 2.0, 0.0)).rgb;
    sum += texture(tex, uv + vec2(0.0, -h.y * 2.0)).rgb;
    sum += texture(tex, uv + vec2(-h.x, h.y)).rgb * 2.0;
    sum += texture(tex, uv + h).rgb * 2.0;
    sum += texture(tex, uv + vec2(h.x, -h.y)).rgb * 2.0;
    sum += texture(tex, uv - h).rgb * 2.0;
    color = vec4(sum / 12.0, 1.0);
}

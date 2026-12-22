// One uniform update for all rooms. UV.x is a local gust phase and UV.y is
// compliance in metres. A plant's root has zero compliance.
@group(1) @binding(0) var<uniform> breeze: vec4<f32>;

fn deform(position: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let t = breeze.x;
    let wave = sin(t + uv.x) + 0.36 * sin(2.8 * t - 1.7 * uv.x);
    let sway = uv.y * breeze.y * (0.54 + 0.46 * wave);
    let view = (u.view * u.model * vec4(position, 1.0)).xyz;
    let fade = smoothstep(23.0, 36.0, length(view));
    return position + vec3(sway, -fade * (1.6 * uv.y + 0.12), 0.38 * sway);
}

fn shade(surface: VertexOut, base: vec4<f32>) -> vec4<f32> {
    return base;
}

// One uniform update for all rooms. UV.x is a local gust phase and UV.y is
// compliance in metres. A plant's root has zero compliance.
@group(1) @binding(0) var<uniform> breeze: vec4<f32>;

fn deform(position: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let t = breeze.x;
    let gust = 0.62 + 0.38 * sin(t + uv.x);
    let ripple = 0.22 * sin(2.8 * t - 1.7 * uv.x);
    // Most of the motion is a broad traveling gust. Only the pliable tips
    // flutter; folded leaves and their stalks stay attached to the soil.
    let flex = uv.y;
    let sway = flex * breeze.y * (gust + ripple);
    let flutter = flex * breeze.y * 0.16 * sin(4.2 * t + uv.x + position.z * 4.0);
    let view = (u.view * u.model * vec4(position, 1.0)).xyz;
    let fade = smoothstep(23.0, 36.0, length(view));
    return position + vec3(sway, -0.12 * sway - fade * (1.85 * flex), 0.42 * sway + flutter);
}

fn shade(surface: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let frost = breeze.z * smoothstep(0.08, 0.54, surface.uv.y);
    return vec4(mix(base.rgb, vec3(0.73, 0.84, 0.92), 0.73*frost), base.a);
}

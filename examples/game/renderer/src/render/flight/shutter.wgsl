// Reproject the visible surface into the preceding camera. All coordinates
// are WebGPU clip space (depth 0..1). The inverse matrices were composed in
// double precision before upload, even on the far side of the channel.
struct Exposure {
    previous: mat4x4<f32>,
    local: mat4x4<f32>,
    // Shutter time in frames, speed, centre of expansion in UV.
    lens: vec4<f32>,
    // From the unjittered displayed image to the scene's depth samples.
    depth_offset: vec4<f32>,
}
@group(0) @binding(0) var<uniform> frame: Exposure;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_multisampled_2d;
@group(0) @binding(3) var linear: sampler;

@vertex fn screen(@builtin(vertex_index) i:u32) -> @builtin(position) vec4<f32> {
    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(xy * 2. - 1., 0., 1.);
}

// The resolved colour can be larger than the jittered depth image.
// Clamp after applying the offset, including at the final half pixel.
fn depth_at(uv:vec2<f32>)->f32 {
    let size = vec2<i32>(textureDimensions(depth));
    let at = vec2<i32>((uv + frame.depth_offset.xy) * vec2<f32>(size));
    return textureLoad(depth, clamp(at, vec2<i32>(0), size - 1), 0);
}

@fragment fn expose(@builtin(position) p:vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene));
    let pixel = vec2<i32>(p.xy);
    let uv = p.xy / size;
    let color = textureLoad(scene, pixel, 0);
    let z = depth_at(uv);
    let clip = vec4(uv * vec2(2., -2.) + vec2(-1., 1.), z, 1.);
    // Exclude the moving airframe in body space. This also keeps the
    // pilot's instruments and hands crisp during a cockpit roll. Open
    // space between the struts still sees the moving scene behind it.
    let local = frame.local * clip;
    let inside = abs(local.xyz - vec3(-1.45, 1.85, 0.) * local.w);
    if all(inside < vec3(5.7, 2.04, 5.93) * local.w) { return color; }
    let old = frame.previous * clip;
    if old.w <= .1 { return color; }
    let prev = vec2(.5, .5) + old.xy / old.w * vec2(.5, -.5);
    let edge = smoothstep(.10, .57, length(uv - .5));
    let speed = frame.lens.y;
    // A short zoom streak at the periphery keeps the sense of forward
    // travel out over deep water, where there may be no nearby geometry.
    let optical = (frame.lens.zw - uv) * (.021 * edge * speed * speed);
    let velocity = ((prev - uv) * frame.lens.x * (.25 + .83 * edge) + optical) * size;
    let pixels = length(velocity);
    if pixels < .72 { return color; }
    let span = min(pixels, min(size.x, size.y) * .046);
    let trail = velocity / pixels * span / size;
    let count = i32(clamp(ceil(span * .56), 3., 11.));
    // Interleaved samples avoid repeated outlines on the longest trails.
    let jitter = fract(52.982 * fract(dot(p.xy, vec2(.06711056, .00583715))));
    var sum = color.rgb * color.rgb;
    var weight = 1.;
    for (var i = 0; i < count; i++) {
        let t = (f32(i) + jitter) / f32(count);
        let tap = clamp(uv + (t - .33) * trail, vec2(.5) / size, 1. - vec2(.5) / size);
        let sampleZ = depth_at(tap);
        let otherW = local.w + (sampleZ - z) * frame.local[2].w;
        // A nearby wing, tree or building must not bleed into the sky.
        let cover = 1. - smoothstep(1.08, 1.42, otherW / max(local.w, .0001));
        let w = cover * (1. - .70 * abs(t - .33));
        let c = textureSampleLevel(scene, linear, tap, 0.).rgb;
        sum += c * c * w;
        weight += w;
    }
    return vec4(sqrt(sum / weight), color.a);
}

// The scene depth is jittered. Both endpoints of a motion vector are NDC
// without jitter. The three-rs resolve handles the NDC-to-UV conversion.
struct Region {
    low: vec4<f32>,
    high: vec4<f32>,
}
struct CameraMotion {
    previous_from_clip: mat4x4<f32>,
    local_from_clip: mat4x4<f32>,
    // Offset applied to NDC, history valid, count of edited regions.
    sample_info: vec4<f32>,
    edits: array<Region, 8>,
}
@group(0) @binding(0) var<uniform> motion: CameraMotion;
@group(0) @binding(1) var scene_depth: texture_depth_2d;

// Reproject out of the viewport to force rejection, including at a cut.
const REJECT = vec4(4., 4., 0., 0.);

@vertex fn screen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let xy = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4(xy * 2. - 1., 0., 1.);
}

@fragment fn camera_motion(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    if motion.sample_info.z == 0. { return REJECT; }
    let uv = position.xy / vec2<f32>(textureDimensions(scene_depth));
    let ndc = (uv - .5) * vec2(2., -2.) - motion.sample_info.xy;
    let depth = textureLoad(scene_depth, vec2<i32>(position.xy), 0);
    let clip = vec4(ndc, depth, 1.);
    if motion.sample_info.w > 0. {
        let p = motion.local_from_clip * clip;
        let local = p.xyz / p.w;
        for (var i = 0u; i < u32(motion.sample_info.w); i++) {
            if all(local >= motion.edits[i].low.xyz) && all(local <= motion.edits[i].high.xyz) {
                return REJECT;
            }
        }
    }
    let old = motion.previous_from_clip * clip;
    if old.w <= 0. { return REJECT; }
    return vec4(ndc - old.xy / old.w, 1., 0.);
}

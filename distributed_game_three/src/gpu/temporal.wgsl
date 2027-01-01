// The scene depth is jittered. Both endpoints of a motion vector are NDC
// without jitter. The color resolve handles the NDC-to-UV conversion.
struct Region {
    low: vec4<f32>,
    high: vec4<f32>,
}
struct CameraMotion {
    current_from_previous: mat4x4f,
    depth_offset: vec4f,
    lens: vec4f,
    inverse_clip: vec4f,
    previous_from_clip: mat4x4<f32>,
    local_from_clip: mat4x4<f32>,
    // Offset applied to NDC, history valid, count of edited regions.
    sample_info: vec4<f32>,
    edits: array<Region, 8>,
}
@group(0) @binding(0) var<uniform> motion: CameraMotion;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
@group(0) @binding(2) var previous_coverage: texture_2d<f32>;
@group(0) @binding(3) var coverage_sampler: sampler;

struct MotionOutput {
    @location(0) velocity: vec4<f32>,
    @location(1) coverage: f32,
}

// Reproject out of the viewport to force rejection, including at a cut.
const REJECT = vec4(4., 4., 0., 0.);

@vertex fn screen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let xy = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4(xy * 2. - 1., 0., 1.);
}

// A removed wall can expose a surface well beyond the edited box. Clip the
// visible segment to each box, stopping at the first opaque surface so an
// edit behind it cannot disturb that surface's history. Both endpoints use
// the same unjittered NDC ray and the current floating origin.
fn crosses_edit(clip: vec4f) -> bool {
    let near = motion.local_from_clip * vec4f(clip.xy, 0., 1.);
    let hit = motion.local_from_clip * clip;
    let start = near.xyz / near.w;
    let ray = hit.xyz / max(hit.w, 1e-8) - start;
    // An axis parallel to a slab must already lie inside it. Give it the
    // entire interval [0, 1] and avoid dividing by zero on centre rays.
    let parallel = abs(ray) < vec3f(1e-8);
    let inverse = 1. / select(ray, vec3f(1.), parallel);
    for (var i = 0u; i < u32(motion.sample_info.w); i++) {
        let low = motion.edits[i].low.xyz;
        let high = motion.edits[i].high.xyz;
        if any(parallel & ((start < low) | (start > high))) { continue; }
        let a = (low - start) * inverse;
        let b = (high - start) * inverse;
        let lo = select(min(a, b), vec3f(0.), parallel);
        let hi = select(max(a, b), vec3f(1.), parallel);
        let enter = max(0., max(lo.x, max(lo.y, lo.z)));
        let leave = min(1., min(hi.x, min(hi.y, hi.z)));
        if enter <= leave { return true; }
    }
    return false;
}

@fragment fn camera_motion(@builtin(position) position: vec4<f32>) -> MotionOutput {
    if motion.sample_info.z == 0. { return MotionOutput(REJECT, 0.); }
    let uv = position.xy / vec2<f32>(textureDimensions(scene_depth));
    let ndc = (uv - .5) * vec2(2., -2.) - motion.sample_info.xy;
    let depth = textureLoad(scene_depth, vec2<i32>(position.xy), 0);
    let clip = vec4(ndc, depth, 1.);
    if motion.sample_info.w > 0. && crosses_edit(clip) {
        return MotionOutput(REJECT, 0.);
    }
    let old = motion.previous_from_clip * clip;
    if old.w <= 0. { return MotionOutput(REJECT, 0.); }
    let prior = old.xy / old.w;
    // A newly exposed surface must not inherit the actor in front of it.
    // Use a majority of the four previous texels to preserve subpixel
    // blending at a stationary silhouette. The object pass writes 1
    // wherever a tracked mesh is visible now.
    let previous_uv = prior * vec2(.5, -.5) + .5 + motion.depth_offset.zw;
    let occupied = textureGather(0, previous_coverage, coverage_sampler, previous_uv);
    let actor = occupied > vec4(.5);
    let count = dot(select(vec4(0.), vec4(1.), actor), vec4(1.));
    // The lower half of the mask marks recently exposed background.
    // Fade that mark over the next few frames as the resolve settles.
    if count >= 3. { return MotionOutput(REJECT, .45); }
    let recent = select(occupied, vec4(0.), actor);
    let decay = dot(recent, vec4(.25)) * .6;
    // Z below .5 rejects history. Above that, encode how much to trust
    // stationary color at a partial silhouette or on recently revealed soil.
    let confidence = select(1. - min(.49, decay * 1.8), .51, count > 0.);
    return MotionOutput(vec4(ndc - prior, confidence, 0.), select(0., decay, decay > .01));
}

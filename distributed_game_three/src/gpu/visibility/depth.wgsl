// Conventional WebGPU depth (0 near, 1 far). A single uncovered depth
// sample must keep the corresponding cell open all the way to the root.
@group(0) @binding(0) var source_depth: texture_depth_2d;
@group(0) @binding(1) var source_level: texture_2d<f32>;
@group(0) @binding(2) var next_level: texture_storage_2d<r32float, write>;

struct Rect { lo: vec2<u32>, hi: vec2<u32> }

// Floor at the leading edge and ceil at the trailing edge. Even a
// source with an odd last row, or only one row, is fully represented.
fn region(at: vec2<u32>, extent: vec2<u32>) -> Rect {
    let size = textureDimensions(next_level);
    return Rect(at * extent / size, ((at + 1u) * extent + size - 1u) / size);
}

@compute @workgroup_size(8, 8)
fn first(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(next_level)) { return; }
    let cells = region(id.xy, textureDimensions(source_depth));
    var far = 0.;
    for (var y = cells.lo.y; y < cells.hi.y; y++) {
        for (var x = cells.lo.x; x < cells.hi.x; x++) {
            far = max(far, textureLoad(source_depth, vec2(x,y), 0));
        }
    }
    textureStore(next_level, id.xy, vec4(far));
}

@compute @workgroup_size(8, 8)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(next_level)) { return; }
    let cells = region(id.xy, textureDimensions(source_level));
    var far = 0.;
    for (var y = cells.lo.y; y < cells.hi.y; y++) {
        for (var x = cells.lo.x; x < cells.hi.x; x++) {
            far = max(far, textureLoad(source_level, vec2(x,y), 0).x);
        }
    }
    textureStore(next_level, id.xy, vec4(far));
}

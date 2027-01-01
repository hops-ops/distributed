// Conventional WebGPU depth (0 near, 1 far). A single uncovered depth
// sample must keep the corresponding cell open all the way to the root.
@group(0) @binding(0) var source_depth: texture_depth_2d;
@group(0) @binding(1) var source_level: texture_2d<f32>;
@group(0) @binding(2) var next_level: texture_storage_2d<r32float, write>;
@group(0) @binding(3) var second_level: texture_storage_2d<r32float, write>;
@group(0) @binding(4) var third_level: texture_storage_2d<r32float, write>;
@group(0) @binding(5) var fourth_level: texture_storage_2d<r32float, write>;

// A complete 16×16 source tile needs no samples from its neighbours.
// Each reduction keeps its maximum in the top-left lane of a disjoint
// square. Every lane reaches each barrier before the next square doubles.
var<workgroup> tile: array<f32, 64>;

fn quad(i: u32, stride: u32) -> f32 {
    return max(max(tile[i], tile[i + stride]),
               max(tile[i + 8u * stride], tile[i + 9u * stride]));
}

@compute @workgroup_size(8, 8)
fn first_four(@builtin(global_invocation_id) id: vec3<u32>,
              @builtin(local_invocation_index) lane: u32) {
    let p = id.xy * 2u;
    let a = max(textureLoad(source_depth, p, 0), textureLoad(source_depth, p + vec2(1u,0u), 0));
    let b = max(textureLoad(source_depth, p + vec2(0u,1u), 0), textureLoad(source_depth, p + 1u, 0));
    let far = max(a,b);
    tile[lane] = far;
    textureStore(next_level, id.xy, vec4(far));
    workgroupBarrier();
    if all(id.xy % 2u == vec2(0u)) {
        let depth = quad(lane, 1u);
        tile[lane] = depth;
        textureStore(second_level, id.xy / 2u, vec4(depth));
    }
    workgroupBarrier();
    if all(id.xy % 4u == vec2(0u)) {
        let depth = quad(lane, 2u);
        tile[lane] = depth;
        textureStore(third_level, id.xy / 4u, vec4(depth));
    }
    workgroupBarrier();
    if lane == 0u {
        textureStore(fourth_level, id.xy / 8u, vec4(quad(0u, 4u)));
    }
}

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

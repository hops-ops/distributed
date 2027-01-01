// Compact opaque instances, leaving the source intact for shadow passes
// and other views. The first five result words are drawIndexedIndirect.
struct Frame {
    clip: mat4x4<f32>,
    count: u32,
    words: u32,
    pyramid: u32,
    bias: f32,
    pixels: vec2<f32>,
    minimum: f32,
    margin: f32,
    start: u32,
}
struct Box { lo: vec4<f32>, hi: vec4<f32> }
struct Command {
    indices: u32,
    instances: atomic<u32>,
    first: u32,
    base: u32,
    start: u32,
    occluded: atomic<u32>,
    candidates: u32,
    small: atomic<u32>,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> boxes: array<Box>;
@group(0) @binding(2) var<storage, read> source: array<u32>;
@group(0) @binding(3) var<storage, read_write> visible: array<u32>;
@group(0) @binding(4) var<storage, read_write> command: Command;
@group(0) @binding(5) var depths: texture_2d<f32>;

fn hidden(lo: vec2<f32>, hi: vec2<f32>, nearest: f32) -> bool {
    let size = vec2<f32>(textureDimensions(depths));
    // Give silhouettes one additional cell on every side in the base mip.
    let pad = vec2(1.) / size;
    let a = clamp(lo - pad, vec2(0.), vec2(1.));
    let b = clamp(hi + pad, vec2(0.), vec2(1.));
    let extent = (b - a) * size;
    let level = min(u32(ceil(log2(max(1., max(extent.x, extent.y))))), textureNumLevels(depths) - 1u);
    let cells = textureDimensions(depths, level);
    let first = min(cells - 1u, vec2<u32>(a * vec2<f32>(cells)));
    let last = min(cells - 1u, vec2<u32>(b * vec2<f32>(cells)));
    // A truncated pyramid can leave a large rectangle spanning unsampled
    // interior cells. Four corners alone cannot prove that box is hidden.
    if any(last > first + 1u) { return false; }
    let row0 = max(textureLoad(depths, first, level).x,
                   textureLoad(depths, vec2(last.x,first.y), level).x);
    let row1 = max(textureLoad(depths, vec2(first.x,last.y), level).x,
                   textureLoad(depths, last, level).x);
    return nearest > max(row0, row1) + frame.bias;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= frame.count { return; }
    let i = frame.start + id.x;
    let bounds = boxes[i];
    let centre = frame.clip * vec4((bounds.lo.xyz + bounds.hi.xyz) * .5, 1.);
    let half_size = (bounds.hi.xyz - bounds.lo.xyz) * .5;
    let dx = frame.clip[0] * half_size.x;
    let dy = frame.clip[1] * half_size.y;
    let dz = frame.clip[2] * half_size.z;
    let radius = abs(dx) + abs(dy) + abs(dz);
    let near = centre - radius;
    let far = centre + radius;
    // Guard both clip sides by the maximum expected projection jitter.
    let width = far.w * (1. + 2. * frame.margin / frame.pixels);
    if far.z < 0. || near.z > far.w || any(near.xy > width) || any(far.xy < -width) {
        return;
    }

    // Project all eight corners for either perspective or orthographic
    // lenses. Never depth-test a box which touches the camera or near plane.
    if near.w > 0. && near.z > 0. && (frame.pyramid != 0u || frame.minimum > 0.) {
        var lo = vec3(1.e30);
        var hi = -lo.xy;
        for (var k=0u; k<8u; k++) {
            let p = centre + select(-dx, dx, (k&1u)!=0u)
                           + select(-dy, dy, (k&2u)!=0u)
                           + select(-dz, dz, (k&4u)!=0u);
            let q = p.xyz / p.w;
            let uv = vec2(.5,-.5)*q.xy + .5;
            lo = min(lo, vec3(uv,q.z));
            hi = max(hi, uv);
        }
        if all((hi-lo.xy)*frame.pixels < vec2(frame.minimum)) {
            atomicAdd(&command.small, 1u);
            return;
        }
        let guard = vec2(frame.margin) / frame.pixels;
        if frame.pyramid != 0u && hidden(lo.xy-guard, hi+guard, lo.z) {
            atomicAdd(&command.occluded, 1u);
            return;
        }
    }
    let slot = atomicAdd(&command.instances, 1u);
    for (var word=0u; word<frame.words; word++) {
        visible[slot * frame.words + word] = source[i * frame.words + word];
    }
}

// Only geometry under tracked roots enters this pass. Test against the depth
// of the colour pass so cutouts, nearer surfaces and transparent overlays
// keep the velocity of the first opaque surface behind them.
struct ObjectPose {
    clip_from_object: mat4x4<f32>,
    custom: array<vec4<f32>, 16>,
    // First palette row, bone count, active morph count, target stride
    palette: vec4<u32>,
}
struct Pair {
    current: ObjectPose,
    previous: ObjectPose,
    valid: vec4<u32>,
}
struct Parameters { custom: array<vec4<f32>, 16> }
var<private> u: Parameters;
@group(1) @binding(0) var<storage, read> poses: array<Pair>;
@group(1) @binding(1) var<storage, read> now_palette: array<vec4<f32>>;
@group(1) @binding(2) var<storage, read> old_palette: array<vec4<f32>>;
@group(2) @binding(0) var<storage, read> deltas: array<u32>;

struct Vertex {
    @builtin(vertex_index) vertex: u32,
    @builtin(instance_index) draw: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
}
struct Endpoints {
    @builtin(position) raster: vec4<f32>,
    @location(0) current: vec4<f32>,
    @location(1) previous: vec4<f32>,
}

fn palette_row(i: u32, old: bool) -> vec4<f32> {
    if old { return old_palette[i]; }
    return now_palette[i];
}

// Match the scene's order: morph in bind space, skin, then custom bend.
// Each bone is a local matrix of the *presented* rig in that frame.
fn endpoint(v: Vertex, pose: ObjectPose, old: bool) -> vec4<f32> {
    var pos = v.position;
    var n = v.normal;
    let data = pose.palette;
    let weights = data.x + 4u * data.y;
    // Offsets and stride are in 32-bit words. A high stride bit means
    // identical vertex columns share a single set of position deltas.
    let stride = data.w & 0x7fffffffu;
    var base = 3u * v.vertex;
    if data.z > 0u && data.w != stride { base = deltas[v.vertex]; }
    for (var i = 0u; i < data.z; i++) {
        let amount = palette_row(weights + i / 4u, old)[i % 4u];
        if amount != 0. {
            let start = i * stride + base;
            let xyz = vec3(deltas[start], deltas[start+1u], deltas[start+2u]);
            pos += bitcast<vec3<f32>>(xyz) * amount;
        }
    }
    if data.y > 0u {
        var skin: mat4x4<f32>;
        for (var k = 0u; k < 4u; k++) {
            if v.weights[k] > 0. {
                let i = data.x + 4u * v.joints[k];
                let bone = mat4x4(palette_row(i, old), palette_row(i+1u, old),
                    palette_row(i+2u, old), palette_row(i+3u, old));
                skin += bone * v.weights[k];
            }
        }
        pos = (skin * vec4(pos, 1.)).xyz;
        n = (skin * vec4(n, 0.)).xyz;
    }
    u.custom = pose.custom;
    return pose.clip_from_object * vec4(deform(pos, n, v.uv), 1.);
}

@vertex fn moving(v: Vertex) -> Endpoints {
    let here = endpoint(v, poses[v.draw].current, false);
    var there = vec4(0.);
    if poses[v.draw].valid.x != 0u {
        there = endpoint(v, poses[v.draw].previous, true);
    }
    let raster = here + vec4(motion.sample_info.xy * here.w, 0., 0.);
    return Endpoints(raster, here, there);
}

@fragment fn object_motion(v: Endpoints) -> MotionOutput {
    let scene_z = textureLoad(scene_depth, vec2<i32>(v.raster.xy), 0);
    // Matrix products were combined in f64 before upload, while the colour
    // pass multiplies model, view and projection separately in f32.
    if abs(scene_z - v.raster.z) > 0.0000006 { discard; }
    // This draw replaces the camera vector. Retain its edit rejection when
    // the removed geometry reveals a tracked actor, while marking coverage.
    if v.previous.w <= 0. || (motion.sample_info.w > 0. && crosses_edit(v.current / v.current.w)) {
        return MotionOutput(REJECT, 1.);
    }
    let velocity = v.current.xy / v.current.w - v.previous.xy / v.previous.w;
    return MotionOutput(vec4(velocity, 1., 1.), 1.);
}

const DG_ENTRY_MASK = 65535u;
const DG_ID_MASK = 4095u;

struct DgLightList {
    mask: u32, // whether to include the four culling bits
    first: u32, // 0 means the entire light set
    count: u32,
}

fn dg_bin(uv: vec2<f32>, z: u32) -> DgLightList {
    let full = DgLightList(DG_ENTRY_MASK, 0u, dg_lights.count);
    if dg_lights.direct != 0u || dg_lights.count == 0u { return full; }
    let tile = min(vec2<u32>(max(uv, vec2(0.)) * vec2<f32>(DG_BINS.xy)), DG_BINS.xy - vec2(1u));
    let first = dg_offset(vec3(tile, z)) * dg_lights.stride;
    let count = dg_lights.cells[first];
    if count > dg_lights.capacity { return full; }
    return DgLightList(DG_ENTRY_MASK, first + 1u, count);
}

fn dg_cluster_clip(clip: vec4<f32>) -> DgLightList {
    if clip.w <= 0. { return DgLightList(DG_ENTRY_MASK, 0u, dg_lights.count); }
    let z = min(u32(clip.w / DG_STEP), DG_BINS.z - 1u);
    return dg_bin(clip.xy * (.5 / clip.w) + .5, z);
}

fn dg_cluster(p: vec3<f32>) -> DgLightList {
    return dg_cluster_clip(dg_lights.view_projection * vec4(p, 1.));
}

fn dg_air(uv: vec2<f32>) -> DgLightList {
    return dg_bin(uv, DG_BINS.z);
}

// Optional acceleration only. Direct and overflow queries keep their
// exhaustive lists. An overflowing subset or a long ray uses the broad
// list with the same per-entry depth test.
fn dg_subset(list: DgLightList, slot: u32, mask: u32) -> DgLightList {
    if list.first == 0u || list.count > DG_PREFIX_LIMIT || slot >= 4u || !dg_use_subsets() {
        return list;
    }
    let lengths = dg_lights.cells[list.first + DG_SUBSET_COUNTS];
    let count = (lengths >> (slot * 8u)) & 255u;
    if count > DG_SUBSET_LIMIT { return list; }
    return DgLightList(mask, dg_subset_start(list.first, slot), count);
}

// Bits 12 through 15 select a quarter. A zero bit disables rejection.
// The short lists already omit unreachable quarters. Their additional
// orientation bits are valid only for one-sided direct illumination.
fn dg_surface_list(p: vec3<f32>, bit: u32) -> DgLightList {
    return dg_subset(dg_cluster(p), countTrailingZeros(bit) - 12u, DG_ID_MASK);
}

fn dg_direct_list(p: vec3<f32>, bit: u32) -> DgLightList {
    return dg_subset(dg_cluster(p), countTrailingZeros(bit) - 12u, DG_ENTRY_MASK);
}

fn dg_air_list(uv: vec2<f32>, limit: u32) -> DgLightList {
    // Combine two adjacent four-metre tags. Longer rays use the broad list.
    return dg_subset(dg_air(uv), limit >> 13u, DG_ENTRY_MASK);
}

fn dg_entry(list: DgLightList, i: u32) -> u32 {
    // A direct or overflow list has no culling tags.
    if list.first == 0u { return i; }
    let pair = dg_lights.cells[list.first + i / 2u];
    return (pair >> (16u * (i & 1u))) & list.mask;
}

fn dg_source(entry: u32) -> u32 {
    return entry & DG_ID_MASK;
}

fn dg_index(list: DgLightList, i: u32) -> u32 {
    return dg_source(dg_entry(list, i));
}

// A set bit means this source cannot reach the fragment's quarter of
// the depth slice. Outside the viewport, disable this refinement.
// The final subdivision extends to infinity.
fn dg_depth_bit_clip(clip: vec4<f32>) -> u32 {
    if any(abs(clip.xy) > vec2(clip.w)) { return 0u; }
    let level = min(u32(clip.w * (4. / DG_STEP)), 4u * DG_BINS.z - 1u);
    return 1u << (12u + (level & 3u));
}

fn dg_depth_bit(p: vec3<f32>) -> u32 {
    return dg_depth_bit_clip(dg_lights.view_projection * vec4(p, 1.));
}

// Air tags encode the earliest possible contributor depth. Entries
// above this value cannot reach the visible part of the camera ray.
fn dg_air_limit(end: vec3<f32>) -> u32 {
    let clip = dg_lights.view_projection * vec4(end, 1.);
    let last = min(u32(max(0., clip.w) * (2. / DG_STEP)), 14u);
    return (last << 12u) | DG_ID_MASK;
}

// The standard emitter. Games may add their own angular profiles using
// light.custom while keeping the same selection and material equations.
fn dg_attenuation(light: DgLocalLight, toward: vec3<f32>, distance2: f32) -> f32 {
    let edge = max(0., 1. - distance2 / (light.range * light.range));
    let facing = dot(light.direction, -toward);
    var gain = 1.;
    var core = .25;
    if light.shape == 1u {
        gain = smoothstep(light.size.y, light.size.x, facing);
    } else if light.shape == 2u {
        gain = max(0., facing);
        core += 4. * light.size.x * light.size.y;
    }
    return gain * edge * edge / (distance2 + core);
}

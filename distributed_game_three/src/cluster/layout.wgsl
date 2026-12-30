// Two 8-bit coordinate triples describe a closed box, one for the low
// corner, one for the high corner. The air bounds are independent of Z.
struct DgLocalLight {
    at: vec3<f32>,
    range: f32,
    power: vec3<f32>,
    layers: u32,
    direction: vec3<f32>,
    shape: u32, // 0 point, 1 spot, 2 rectangle
    size: vec2<f32>, // spot cosine pair or rectangle half size
    custom: vec2<f32>,
    bounds: vec3<u32>, // low XYZ, high XYZ, then both XY pairs for air
    air_range: f32,
}

struct DgLightGrid {
    view_projection: mat4x4<f32>,
    count: u32,
    stride: u32,
    capacity: u32,
    direct: u32,
    sources: array<DgLocalLight,DG_CAPACITY>,
    cells: array<u32>,
}

fn dg_offset(id: vec3<u32>) -> u32 {
    return id.x + DG_BINS.x * (id.y + DG_BINS.y * id.z);
}

// A 512-entry cell normally has unused space after its broad list. While
// that list fits in 190 entries, use the tail for four shorter lists of
// 80 entries and a final word of four byte counts. All offsets here are
// relative to the first index word, just after the broad count.
const DG_PREFIX_LIMIT = 190u;
const DG_SUBSET_LIMIT = 80u;
const DG_SUBSET_COUNTS = (DG_PREFIX_LIMIT + 4u * DG_SUBSET_LIMIT) / 2u;

fn dg_use_subsets() -> bool {
    // On small scenes the extra stores cost more than scanning the list.
    return dg_lights.count >= 96u && dg_lights.stride > 1u + DG_SUBSET_COUNTS
        && dg_lights.capacity >= DG_PREFIX_LIMIT;
}

fn dg_subset_start(first: u32, slot: u32) -> u32 {
    return first + (DG_PREFIX_LIMIT + slot * DG_SUBSET_LIMIT) / 2u;
}

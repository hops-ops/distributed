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

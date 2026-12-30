// Each cell lies below the visible land and above sea level. Only the
// occlusion pass uses this mesh. See aviation/scenery/ridges.rs.
struct Cell {
    edges: vec4<f32>,
    heights: vec4<f32>,
}
@group(0) @binding(0) var<uniform> camera: mat4x4<f32>;
@group(0) @binding(1) var<storage, read> cells: array<Cell>;

@vertex fn main(@builtin(vertex_index) id: u32) -> @builtin(position) vec4<f32> {
    let cell = cells[id / 6u];
    let i = array(0u, 1u, 2u, 2u, 1u, 3u)[id % 6u];
    let x = select(cell.edges.x, cell.edges.z, (i & 1u) == 1u);
    let z = select(cell.edges.y, cell.edges.w, i >= 2u);
    return camera * vec4(x, cell.heights[i], z, 1.);
}

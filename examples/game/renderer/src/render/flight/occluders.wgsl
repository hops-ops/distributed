// Use exactly the terrain triangles drawn by coast.wgsl, including seams.
// No stale depth from trees, aircraft, other cameras or old frames.
@group(0) @binding(0) var<uniform> camera: mat4x4<f32>;
@group(0) @binding(1) var<storage, read> chart: array<SurveyPost>;
@group(0) @binding(2) var<storage, read> patches: array<u32>;

fn groundAt(i: u32) -> f32 { return chart[i].height; }

@vertex fn main(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32)
    -> @builtin(position) vec4<f32> {
    let base = patches[instance];
    let corner = vec2(base & 65535u, base >> 16u);
    let at = corner + vec2(vertex % 9u, vertex / 9u);
    let xy = axisMetres(vec2<f32>(at) - 380.);
    let height = groundAt(at.y * 761u + at.x);
    return camera * vec4(xy.x, height, -xy.y, 1.);
}

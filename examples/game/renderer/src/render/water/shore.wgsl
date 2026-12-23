// First 1024 entries are the phase room lookup, followed by bounded 40x40
// room histories. Sample across room cuts as well as within a room.
@group(1) @binding(1) var<storage,read> shore_data: array<u32>;
fn shore_cell(pixel: vec2<i32>) -> vec4<f32> {
    let wrapped = ((pixel % 1280) + 1280) % 1280;
    let room = wrapped / 40;
    let local = wrapped % 40;
    let slot = i32(shore_data[u32(room.x + room.y * 32)]) - 1;
    if slot < 0 { return vec4(0.0); }
    let sample=unpack4x8unorm(shore_data[u32(1024 + slot * 1600 + local.y * 40 + local.x)]);
    return sample*vec4(1.,1.,0.125,1.);
}
fn shore_sample(uv: vec2<f32>) -> vec4<f32> {
    let p = uv * 40.0 - 0.5;
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    return mix(mix(shore_cell(i),shore_cell(i+vec2(1,0)),f.x),
               mix(shore_cell(i+vec2(0,1)),shore_cell(i+vec2(1,1)),f.x),f.y);
}

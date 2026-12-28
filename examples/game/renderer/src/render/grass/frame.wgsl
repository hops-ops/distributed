// Mirrors render/grass.rs. Only room metadata is refreshed as water moves.
struct GrassRoom {
    origin: vec4<f32>,  // render centre xz, absolute phase of SW corner xy
    levels: vec4<f32>,
    // Room seed, form (0 mixes local grasses), and the corners of what is mown.
    planting: vec4<u32>,
}
struct GrassFrame {
    eye: vec4<f32>,          // position, wind multiplier
    contact: vec4<f32>,      // corner xz, texels per metre, height scale
    density: vec4<f32>,      // peak, half distance, exponent, cutoff
    fog: vec4<f32>,          // where it begins and where it is complete (m)
    starts: vec4<u32>,       // first instance of each detail batch
    sides: array<vec4<f32>,4>, // normalized left, right, bottom and top planes
    rooms: array<GrassRoom,25>,
    warning_count: u32,
    near_end: f32,
    middle_end: f32,
    far_end: f32,
    warnings: array<vec4<f32>,WARNING_CAPACITY>,
}

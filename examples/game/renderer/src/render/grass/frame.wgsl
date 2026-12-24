// Mirrors render/grass.rs. Only room metadata is refreshed as water moves.
struct GrassRoom {
    origin: vec4<f32>,  // render centre xz, absolute phase of SW corner xy
    levels: vec4<f32>,
    planting: vec4<u32>, // room seed, form (0 mixes local grasses), spare, spare
}
struct GrassFrame {
    eye: vec4<f32>,          // position, wind multiplier
    contact: vec4<f32>,      // corner xz, texels per metre, height scale
    density: vec4<f32>,      // peak, half distance, exponent, cutoff
    starts: vec4<u32>,       // first instance of each detail batch
    season: vec4<f32>,       // drying, autumn curing, winter litter, preview or live year
    rooms: array<GrassRoom,25>,
    warning_count: u32,
    near_end: f32,
    middle_end: f32,
    far_end: f32,
    warnings: array<vec4<f32>,WARNING_CAPACITY>,
}

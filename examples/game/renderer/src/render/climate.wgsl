// Matches Environment::advance. All landscape passes use the same snapshot.
struct Climate {
    field: vec4<f32>, // time, wind, rain, daylight
    heat: vec4<f32>,  // snow, first three coals
    edge: vec4<f32>,  // last two coals, orbit distance, signed camera water depth
    haze: vec4<f32>,  // horizon RGB, ground moisture
    ground: vec4<f32>, // snow cover, wave phase, wave speed, water level
    sun: vec4<f32>, // direction XYZ, daylight
    moon: vec4<f32>, // direction XYZ, night
    solar: vec4<f32>, // beam tint RGB, strength
    air: vec4<f32>, // clouds, fog, storm, sunset
    wind: vec4<f32>, // horizontal wind, advected offset XZ
    strike: vec4<f32>, // direction XYZ, return stroke
    optics: vec4<f32>, // flash, rainbow, season, moonlight
    dome: vec4<f32>, // two panorama pages, interpolation, authored formation
};
@group(1) @binding(0) var<uniform> climate: Climate;

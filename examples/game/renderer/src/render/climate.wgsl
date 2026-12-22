// Matches Environment::advance. All landscape passes use the same snapshot.
struct Climate {
    field: vec4<f32>, // time, wind, rain, daylight
    heat: vec4<f32>,  // snow, first three coals
    edge: vec4<f32>,  // last two coals, orbit distance, precipitation travel
    haze: vec4<f32>,  // horizon RGB, ground moisture
    ground: vec4<f32>, // snow cover, wave phase, wave speed, reserved
};
@group(1) @binding(0) var<uniform> climate: Climate;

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
    region_stone: vec4<f32>, // normalized pigment RGB, optional material strength
    region_earth: vec4<f32>,
    region_timber: vec4<f32>,
    region_canopy: vec4<f32>,
    region_accent: vec4<f32>,
};
@group(1) @binding(0) var<uniform> climate: Climate;

// Mix pigments at the material stage. This retains the surface lighting,
// local shade, wet film, season and snow cover from the generated world.
fn regional_color(source:vec3<f32>, pigment:vec3<f32>, amount:f32)->vec3<f32> {
    let value=dot(source,vec3(.2126,.7152,.0722));
    let transfer=mix(vec3(value),source,.19)*pigment;
    return mix(source,transfer,climate.region_stone.w*amount);
}

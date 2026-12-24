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
    grass: vec4<f32>, // drying, autumn curing, winter litter, flowering
    region_stone: vec4<f32>, // normalized pigment RGB, optional material strength
    region_earth: vec4<f32>,
    region_timber: vec4<f32>,
    region_canopy: vec4<f32>,
    region_accent: vec4<f32>,
    deposits: vec4<f32>, // live clock, fraction between the two samples
    weather_pages: array<vec4<u32>,111>, // 21×21 packed snow/wetness pairs
};
@group(1) @binding(0) var<uniform> climate: Climate;

// Mix pigments at the material stage. This retains the surface lighting,
// local shade, wet film, season and snow cover from the generated world.
fn regional_color(source:vec3<f32>, pigment:vec3<f32>, amount:f32)->vec3<f32> {
    let value=dot(source,vec3(.2126,.7152,.0722));
    let transfer=mix(vec3(value),source,.19)*pigment;
    return mix(source,transfer,climate.region_stone.w*amount);
}

// Maps the rolling room window into the same 10 m lattice as the local
// snow budget. Render Z runs south. The authority's horizontal Y runs north.
fn deposit_node(cell:vec2<u32>)->vec2<f32> {
    let i=cell.x+cell.y*21u;
    let values=unpack4x8unorm(climate.weather_pages[i/4u][i%4u]);
    return mix(values.xy,values.zw,climate.deposits.y);
}
fn deposition(position:vec3<f32>)->vec2<f32> {
    if climate.deposits.x<.5 { return vec2(climate.ground.x,climate.haze.w); }
    let p=clamp(vec2(position.x,-position.z)*.1+10.,vec2(0.),vec2(20.));
    let i=min(vec2<u32>(p),vec2(19u));
    let f=p-vec2<f32>(i);
    return mix(mix(deposit_node(i),deposit_node(i+vec2(1u,0u)),f.x),
        mix(deposit_node(i+vec2(0u,1u)),deposit_node(i+vec2(1u,1u)),f.x),f.y);
}

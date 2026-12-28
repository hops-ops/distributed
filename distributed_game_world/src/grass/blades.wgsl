// Reusable blade description, independent of terrain and camera layout.
// Rise, horizontal reach and twist describe a curved leaf, not a quad.
struct Blade {
    root: vec4<f32>,      // xyz, half width
    tip: vec4<f32>,       // displacement to tip, twist (flowering culms store form)
    pigment: vec3<f32>,   // linear RGB
    finish: u32,          // unorm16 pair: azimuth in turns, dry leaf fraction
}

// Each removable row reaches its coarser neighbour before that batch
// replaces it. 0 and 1 stay fixed, so the silhouette and ear never jump.
fn grass_row(row:f32, distance:f32, ends:vec3<f32>)->f32 {
    if row == 0. || row == 1. { return row; }
    let f = smoothstep(.64*ends, ends, vec3(distance));
    var t = row;
    if row == .25 {return mix(row,0.,f.x);}
    if row == .875 {t = mix(t,.75,f.x);}
    if row >= .75 {t = mix(t,.5,f.y);}
    return mix(t,0.,f.z);
}

// Every prefix of this two-dimensional sequence covers the patch. Independent
// rotations and small jitter keep the triangular lattice out of the skyline.
fn grass_offset(index:u32, key:u32) -> vec2<f32> {
    let rotation = unpack2x16unorm(grass_hash(key));
    let jitter = unpack2x16snorm(grass_hash(key + index * 239u)) * .008;
    return fract(vec2(.754877666, .569840291) * f32(index) + rotation + jitter);
}

// wind.xy is the current velocity. wind.zw is the weather system's
// integrated (opposite) cloud displacement, including past weather. Using
// the current speed times elapsed time would jump when a storm passed.
fn grass_wind(phase:vec2<f32>, wind:vec4<f32>, seconds:f32, flutter:f32, strength:f32) -> vec2<f32> {
    let dir = normalize(wind.xy + vec2(.001,.002));
    let crosswind = vec2(-dir.y,dir.x);
    // Integral periods keep even a swaying stem continuous across a phase wrap.
    let travel = (phase + fract(wind.zw*(.48/1280.))) * 6.2831853;
    let roll = sin(dot(travel,vec2(83.,-131.)) + .8*sin(dot(travel,vec2(44.,39.))));
    let puff = sin(dot(travel,vec2(163.,121.)) + .7*roll);
    let fine = sin(dot(travel,vec2(417.,-352.)) + flutter*.7 + seconds*1.3);
    let gust = .38 + .20*roll + .12*puff + .08*fine;
    return (dir*gust + crosswind*(.07*fine + .12*puff)) * strength;
}

// Local stands are mixed at two scales. Cool openings favour broad oats.
// Fine fescue colonises drier clumps. Leave some neighbouring individuals
// in the stand rather than drawing a sharp border around each climate.
fn grass_form(override_form:u32, straw:f32, shade:f32, clump:f32, tuft:f32, variation:f32)->u32 {
    if override_form!=0u {return override_form-1u;}
    let value = .56*clump+.27*tuft+.17*variation;
    if value<.27+.39*straw {return 1u;}
    if value>.77-.44*shade {return 2u;}
    return 0u;
}

// Living leaves and hollow, weathered stems respond differently to
// species and regional pigment. These are linear reflectances.
fn grass_green(shade:f32, vigor:f32, hue:f32) -> vec3<f32> {
    // Meadows are olive: they reflect about two thirds as much red as green.
    let fresh = mix(vec3(.112,.178,.020), vec3(.300,.372,.050), hue);
    let glade = mix(fresh, vec3(.080,.132,.026), shade*.74);
    return glade * mix(vec3(.78,.82,.74),vec3(1.21,1.12,.90),vigor);
}

fn grass_straw(hue:f32, clump:f32)->vec3<f32> {
    let stem = mix(vec3(.255,.104,.032),vec3(.74,.463,.18),hue);
    return mix(stem,vec3(.76,.62,.37),clump*.36+.12*hue);
}

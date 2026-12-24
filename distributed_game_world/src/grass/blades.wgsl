// Reusable blade description, independent of terrain and camera layout.
// Rise, horizontal reach and twist describe a curved leaf, not a quad.
struct Blade {
    root: vec4<f32>,      // xyz, half width
    tip: vec4<f32>,       // displacement to tip, twist (flowering culms store form)
    pigment: vec4<f32>,   // linear RGB, natural azimuth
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

fn grass_hash(word:u32) -> u32 {
    var x = word;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return x ^ (x >> 16u);
}

// Every prefix of this two-dimensional sequence covers the patch. Independent
// rotations and small jitter keep the triangular lattice out of the skyline.
fn grass_offset(index:u32, key:u32) -> vec2<f32> {
    let rotation = unpack2x16unorm(grass_hash(key));
    let jitter = unpack2x16snorm(grass_hash(key + index * 239u)) * .008;
    return fract(vec2(.754877666, .569840291) * f32(index) + rotation + jitter);
}

// Value noise on a torus. A phase wrap, unlike a floating-origin rebase,
// actually changes the numeric coordinates supplied by the caller.
fn grass_noise(p:vec2<f32>, cells:u32) -> f32 {
    let q = p * f32(cells);
    let a = vec2<u32>(floor(q)) % vec2(cells);
    let b = (a + vec2(1u)) % vec2(cells);
    let f = fract(q);
    let t = f * f * (3. - 2. * f);
    let key = vec4(a.x,b.x,a.x,b.x) + vec4(a.yy,b.yy) * 65537u;
    let v = vec4<f32>(vec4(grass_hash(key.x),grass_hash(key.y),grass_hash(key.z),grass_hash(key.w))) / 4294967296.;
    return mix(mix(v.x,v.y,t.x),mix(v.z,v.w,t.x),t.y);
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

// A cool lower canopy and warm translucent new leaves. All values are linear.
fn grass_pigment(ripe:f32, shade:f32, vigor:f32, hue:f32, season:f32) -> vec3<f32> {
    let fresh = mix(vec3(.047,.177,.016), vec3(.197,.387,.039), hue);
    let glade = mix(fresh, vec3(.034,.133,.049), shade*.74);
    let summer = glade * mix(vec3(.64,.79,.83),vec3(1.19,1.14,.93),vigor);
    let straw = mix(vec3(.214,.143,.037),vec3(.62,.464,.162),hue);
    let late = smoothstep(.31,.59,season) * (1. - smoothstep(.82,1.,season));
    let gold = smoothstep(.14,.94,ripe + .62*late + .17*(1.-vigor));
    return mix(summer,straw,gold);
}

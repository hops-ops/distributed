fn grass_hash(word:u32) -> u32 {
    var x = word;
    x = (x ^ (x >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return x ^ (x >> 16u);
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

// The same periodic fields control both live blade density and the
// pigment of the ground underneath. Larger colonies are separated by
// irregular bare patches, with tufts and little gaps at their edges.
struct GrassPattern {
    cover: f32,
    stature: f32,
    tone: f32,
}
fn grass_pattern(phase:vec2<f32>, bunch:f32, tuft:f32, bank:f32)->GrassPattern {
    // Periods of about 5.4 m, .62 m and .24 m. The weighted field avoids
    // abrupt circles or boundaries at the CPU's 2.5 m dispatch tiles.
    let colony = grass_noise(phase,237u);
    let field = .62*colony+.26*bunch+.12*tuft;
    let cover = mix(.025,1.,smoothstep(.30,.63,field));
    let stature = smoothstep(.22,.70,.70*colony+.30*bunch);
    // Damp hollows support taller shoots between colonies. The bank is
    // height above local water, shared by the turf and the blade roots.
    let moisture = .76*(1.-smoothstep(.14,.76,bank));
    return GrassPattern(mix(cover,1.,moisture),mix(stature,1.,moisture),colony);
}

// The terrain and the blade pass sample this field at the same world
// phase. Only the blade pass resolves individual shoots within a clump.
struct GrassCanopy {
    clump: f32,
    cured: f32,    // share of the standing stems
    litter: f32,   // fallen fraction of all stems
    fading: f32,   // tip bleaching on living leaves
}

fn grass_canopy(phase:vec2<f32>, stand:vec2<f32>, bank:f32, wet:f32,
                season:vec4<f32>, vigor:f32)->GrassCanopy {
    let straw = stand.x;
    let shade = stand.y;
    // Same partition as grass::Stand::fuel. Fallen stems no longer
    // count towards the fraction of straw standing above the ground.
    let dead = clamp(.025 + .65*straw + season.x*(1.-.35*shade) + season.y, 0., .94);
    let fallen = dead*(.06 + season.z + .12*shade);
    let standing = (dead-fallen)/(1.-fallen);

    // Curing moves through tufts, leaving isolated green shoots. The
    // variation vanishes at both endpoints of the seasonal survey.
    let clump = grass_noise(phase,486u);
    let neighbourhood = 1.28*(.5-clump)+.70*(.5-vigor);
    let share = standing + neighbourhood*standing*(1.-standing);

    // Sun-exposed leaves lose colour from the tip while the crown
    // remains alive. Moist hollows and sheltered stands stay greener.
    let exposure = smoothstep(.11,.51,bank)*(1.-.90*shade);
    let ridge = smoothstep(.48,1.3,bank);
    let stress = .40*season.w + .83*straw + .69*standing + .15*ridge;
    let variation = .72*(.5-clump)+.29*(.5-vigor);
    let dry = exposure*smoothstep(.14,.85,stress+variation);
    return GrassCanopy(clump,share,fallen,dry*(1.-.36*wet));
}

fn grass_bleaching(canopy:GrassCanopy, rank:f32)->f32 {
    return canopy.fading*(.58+.42*rank);
}

fn grass_straw_tint(dry:f32)->f32 {
    return smoothstep(.13,.93,dry);
}

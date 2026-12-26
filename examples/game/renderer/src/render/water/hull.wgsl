// Pure counterpart to water::boats::HullDisplacement::sample.
// Packed input vectors are center/heading, radii/amplitudes, bias/dimensions.
struct HullContactSample {
    height: f32,
    slope: vec2<f32>,
    foam: f32,
    exclusion: f32,
};

fn hull_contact_sample(point: vec2<f32>, frame: vec4<f32>, wave: vec4<f32>, shape: vec4<f32>) -> HullContactSample {
    let empty = HullContactSample(0., vec2(0.), 0., 0.);
    if wave.z <= 0. { return empty; }
    let forward = frame.zw;
    let crosswise = vec2(-forward.y, forward.x);
    let delta = point - frame.xy;
    let local = vec2(dot(delta, forward), dot(delta, crosswise));
    let uv = local / wave.xy;
    let r2 = dot(uv, uv);
    const inner: f32 = .93;
    const crest: f32 = 1.38;
    const outer: f32 = 2.30;
    if r2 >= outer * outer { return empty; }

    // The asymmetric cross section narrows toward the raised bow.
    let t = local.x / shape.z;
    let a = min(abs(t), 1.);
    let fore = clamp(t, 0., 1.);
    let sheer = .13*a*a*a + .09*fore*fore*fore*fore;
    let along = clamp(t, -1., 1.);
    let spread = sqrt(max(0., 1.-a*a)) * (1.-.25*along) + .06*(1.-along);
    let beam = shape.w * spread * max(.18, .72-2.2*sheer);
    let margin = min(.035, .025*shape.w/.58);
    let edge = min(shape.z*(1.-abs(t)), beam+margin-abs(local.y));
    let feather = clamp(edge/.045, 0., 1.);
    let exclusion = feather*feather*(3.-2.*feather);

    let r = sqrt(r2);
    if r <= inner { return HullContactSample(0., vec2(0.), 0., exclusion); }
    let shoulder = r < crest;
    let low = select(crest, inner, shoulder);
    let high = select(outer, crest, shoulder);
    const trough: f32 = (crest-inner)*(crest+inner)/((outer-crest)*(outer+crest));
    let weight = select(-trough, 1., shoulder);
    let k = clamp((r-low)/(high-low), 0., 1.);
    let profile = 16.*k*k*(1.-k)*(1.-k)*weight;
    let radial = 32.*k*(1.-k)*(1.-2.*k)*weight/(high-low);
    let direction = uv/r;
    let lead = dot(shape.xy, direction);
    let angular = 1.+lead;
    let turn = (shape.xy-lead*direction)/r;
    let gradient = wave.z*(radial*angular*direction+profile*turn)/wave.xy;
    let slope = forward*gradient.x + crosswise*gradient.y;
    let foam = select(0., wave.w*profile*(.55+.45*lead), shoulder);
    return HullContactSample(wave.z*profile*angular, slope, foam, exclusion);
}

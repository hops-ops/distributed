// A material supplies linear colours and a unit world normal. All directions
// point away from the surface. Emission is applied once, outside the light loop.
struct DgSurface {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    metallic: f32,
    emission: vec3<f32>,
    occlusion: f32,
    transmission: f32,
    subsurface: f32,
}

fn dg_surface(albedo: vec3<f32>, normal: vec3<f32>, roughness: f32, metallic: f32) -> DgSurface {
    return DgSurface(albedo, normal, clamp(roughness,.04,1.), clamp(metallic,0.,1.), vec3(0.), 1., 0., 0.);
}

// A thin film polishes the surface. Standing water also follows the ripples.
fn dg_wet(input: DgSurface, film: vec2<f32>, water_normal: vec3<f32>) -> DgSurface {
    var s = input;
    s.normal = normalize(mix(input.normal, water_normal, .95 * film.y));
    s.roughness = mix(mix(input.roughness, min(input.roughness,.36), film.x), .07, film.y);
    return s;
}

// Diffuse response, wrapped by the scattering of fibres or skin, and a
// GGX highlight with Schlick Fresnel and correlated Smith visibility.
// The result includes the incident cosine. Multiply it by light intensity.
fn dg_response(s: DgSurface, eye: vec3<f32>, toward: vec3<f32>) -> vec3<f32> {
    let nl = dot(s.normal, toward);
    let wrap = .08 + .50 * s.subsurface;
    let diffuse = mix(clamp((nl + wrap) / (1. + wrap), 0., 1.), max(-nl,0.), s.transmission);
    let matte = s.occlusion * (1. - s.metallic) * diffuse * s.albedo * .31830989;
    if nl <= 0. { return matte; }
    let nv = max(.01, dot(s.normal, eye));
    let ray = eye + toward;
    let h = ray * inverseSqrt(max(dot(ray,ray), .000001));
    let nh = clamp(dot(s.normal,h), 0., 1.);
    let vh = clamp(dot(eye,h), 0., 1.);
    let a = max(.02, s.roughness * s.roughness);
    let aa = a * a;
    let x = 1. - nh*nh * (1. - aa);
    let distribution = .31830989 * aa / (x*x);
    let view_mask = nl * sqrt(nv*nv * (1. - aa) + aa);
    let light_mask = nv * sqrt(nl*nl * (1. - aa) + aa);
    let visible = .5 / max(.0001, view_mask + light_mask);
    let f0 = mix(vec3(.04), s.albedo, s.metallic);
    let fresnel = f0 + (1. - f0) * pow(1. - vh, 5.);
    return matte * (1. - fresnel) + fresnel * (nl * distribution * visible);
}

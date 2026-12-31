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

// Terms shared by every emitter at the same fragment.
struct DgResponse {
    normal: vec3<f32>,
    eye: vec3<f32>,
    diffuse: vec3<f32>,
    f0: vec3<f32>,
    wrap: f32,
    transmission: f32,
    nv: f32,
    aa: f32,
    view_mask: f32,
}

fn dg_prepare_response(s: DgSurface, eye: vec3<f32>) -> DgResponse {
    let nv = max(.01, dot(s.normal, eye));
    let a = max(.02, s.roughness * s.roughness);
    let aa = a * a;
    return DgResponse(
        s.normal, eye, s.occlusion * (1. - s.metallic) * s.albedo * .31830989,
        mix(vec3(.04), s.albedo, s.metallic), .08 + .50 * s.subsurface,
        s.transmission, nv, aa, sqrt(nv*nv * (1. - aa) + aa),
    );
}

// Diffuse response, wrapped by the scattering of fibres or skin, and a
// GGX highlight with Schlick Fresnel and correlated Smith visibility.
// The result includes the incident cosine. Multiply it by light intensity.
fn dg_prepared_response(s: DgResponse, toward: vec3<f32>, nl: f32) -> vec3<f32> {
    let diffuse = mix(clamp((nl + s.wrap) / (1. + s.wrap), 0., 1.), max(-nl,0.), s.transmission);
    let matte = diffuse * s.diffuse;
    if nl <= 0. { return matte; }
    let ray = s.eye + toward;
    let h = ray * inverseSqrt(max(dot(ray,ray), .000001));
    let nh = clamp(dot(s.normal,h), 0., 1.);
    let vh = clamp(dot(s.eye,h), 0., 1.);
    let x = 1. - nh*nh * (1. - s.aa);
    let distribution = .31830989 * s.aa / (x*x);
    let view_mask = nl * s.view_mask;
    let light_mask = s.nv * sqrt(nl*nl * (1. - s.aa) + s.aa);
    let visible = .5 / max(.0001, view_mask + light_mask);
    let edge = 1. - vh;
    let edge2 = edge * edge;
    let fresnel = s.f0 + (1. - s.f0) * (edge2 * edge2 * edge);
    return matte * (1. - fresnel) + fresnel * (nl * distribution * visible);
}

fn dg_response(s: DgSurface, eye: vec3<f32>, toward: vec3<f32>) -> vec3<f32> {
    return dg_prepared_response(dg_prepare_response(s, eye), toward, dot(s.normal, toward));
}

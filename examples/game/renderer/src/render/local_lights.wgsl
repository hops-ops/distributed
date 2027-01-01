// The colour of the source, the material and its response are independent
// of how this profile shapes the beam. Positions are in world space.
const TOWN_LIGHT = 1u;
const DYNAMIC_LIGHT = 2u;
const BOWL_LIGHT = 4u;

// The receiver inside a room uses the room's own lighting instead.
var<private> street_open = 0.;
var<private> receiver_inside = 0.;

fn dg_incident(light: DgLocalLight, p: vec3<f32>, toward: vec3<f32>, d2: f32) -> vec3<f32> {
    if (light.layers & DYNAMIC_LIGHT) != 0u {
        var spill = 1. - abs(receiver_inside - indoors(light.at));
        if (light.layers & BOWL_LIGHT) != 0u {
            spill *= smoothstep(.55, 1.2, sqrt(d2)) * (1. - .97 * smoothstep(.38, .80, toward.y));
        }
        return spill * light.power * dg_attenuation(light, toward, d2);
    }
    let side = vec4(light.direction.xz, light.custom);
    let edge = 1. - d2 / (light.range * light.range);
    let energy = light.power * (street_open * edge * edge);
    if light.shape == 1u {
        // The upper edge of the beam dips. Damage and the first obstruction
        // on this road already limited its reach on the CPU.
        return energy * (3.6 * headlight(side, -toward, sqrt(d2)) / (d2 + 150.));
    }
    // A window uses its actual half size. A point uses the lamp shade in
    // custom. Both share the same range and inverse-square calculations.
    let window = light.shape == 2u;
    let half = select(light.custom, light.size, window);
    let hood = select(1., smoothstep(-.05, .45, toward.y), side.w < .1);
    let facing = select(hood, max(0., dot(light.direction, -toward)), window);
    let core = select(.3, .25, window) + 4. * half.x * half.y;
    return energy * (facing / (d2 + core));
}

// Reuse the normal, pigments and thickness already evaluated by each
// material. A leaf supplies its own thinness. Skin, cloth and feathers use
// three-rs's coloured transmission mask. Their sunlight stays specialized.
fn locally_lit(s: VertexOut, input: LitSurface, albedo: vec3<f32>, n: vec3<f32>,
               street: f32, thin: f32, occlusion: f32) -> LitSurface {
    if dg_lights.count == 0u { return input; }
    street_open = evening() * street;
    receiver_inside = indoors(s.position);
    let layers = select(DYNAMIC_LIGHT, DYNAMIC_LIGHT | TOWN_LIGHT, street_open > 0.);
    let pigment = input.thickness_color;
    let tissue = max(pigment.r, max(pigment.g, pigment.b));
    var material = dg_surface(albedo, n, input.roughness, input.metalness);
    material.emission = input.emissive;
    material.occlusion = occlusion;
    material.transmission = clamp(max(thin, tissue), 0., .5);
    material.subsurface = clamp(max(thin, 2. * tissue), 0., .75);
    let view = normalize(u.camera.xyz - s.position);
    var result = input;
    result.emissive = material.emission + dg_local_lighting(material, s.position, view, layers);
    return result;
}

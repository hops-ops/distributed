// Match fallback-water.ts on the unlit combat grid. UVs encode the site
// in room units. The projection hook forwards the original Y (column
// depth) to shade() in red. Moving local pools use the same half-metre samples as prediction.
@group(1) @binding(0) var<storage,read> grid_conditions: array<vec4<f32>>;

fn deform(position:vec3<f32>, normal:vec3<f32>, uv:vec2<f32>) -> vec3<f32> {
    let h=pool_height(uv,grid_conditions[25].x,u.custom[0].x);
    return vec3(position.x,h.x,position.z);
}

fn shade(surface: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let water_conditions = grid_conditions[0];
    let site = surface.uv * 6.28318530718;
    let column_depth = max(0., surface.color.r);
    let t = water_conditions.x;
    let a = dot(site, vec2(9., 5.)) - 2.2 * t;
    let b = dot(site, vec2(-5., 17.)) + 1.7 * t;
    let c = dot(site, vec2(29., -18.)) - 3.9 * t;
    let dist = length(surface.view_position);
    let detail = 1. - smoothstep(15., 52., dist);
    let ripple = 0.035 + 0.035 * water_conditions.y;
    var slope = ripple * vec2(cos(a) + .5*cos(b) + .18*cos(c)*detail,
                              .7*sin(b) - .42*cos(a) + .16*sin(c)*detail);
    let wet = smoothstep(0., .06, column_depth) * detail;
    let rush = wet*surface.color.g;
    let eddy = inlet(surface.uv,t,rush);
    slope += .095*eddy.xy;
    var foam_wake = 0.;
    var height_wake = 0.;
    // The same bounded wake packets as fallback-water.ts. The phase
    // lattice is 32 rooms of 40 m, including the cut between -1 and 0.
    for (var i = 1u; i + 1u < arrayLength(&grid_conditions); i += 2u) {
        let contact = grid_conditions[i];
        if contact.w <= 0. || wet <= 0. { break; }
        let age = contact.z;
        var d = surface.uv * 40. - contact.xy;
        d -= 1280. * floor(d / 1280. + vec2(.5));
        let front = 2.5 * age;
        if dot(d,d) > (front + 2.) * (front + 2.) { continue; }
        let v = grid_conditions[i+1u].xy;
        d -= v * (.043 * age / (age + .18));
        let metric = d - v * (.29 * dot(d,v) / (8. + dot(v,v)));
        let distance = sqrt(max(dot(d,metric), .0001));
        let r = distance - front;
        let fade = smoothstep(0., .05, age) * (1. - smoothstep(2.4, 3.2, age));
        let envelope = contact.w * fade * exp(-1.98*age - 3.*r*r);
        let crest = cos(12.*r);
        height_wake += envelope * crest;
        slope += .031 * wet * envelope * (6.*r*crest + 12.*sin(12.*r)) * metric/distance;
        let broken = smoothstep(-.5, .6, sin(dot(d, vec2(13.,19.)) + age*4.));
        foam_wake += envelope * smoothstep(.72,1.,crest) * broken;
    }
    let normal = normalize(vec3(slope.x, 1., slope.y));
    // The world mesh is mirrored on Z to match the left-handed client.
    let eye = normalize((u.camera.xyz - surface.position) * vec3(1., 1., -1.));
    let fresnel = 0.021 + 0.979 * pow(1. - clamp(dot(eye, normal), 0., 1.), 5.);
    let column = 1. - exp(-column_depth * 4.7);
    var color = mix(vec3(.15, .76, .68), vec3(.025, .26, .37), column);
    color *= 1. + .075*sin(a) + .046*sin(b);

    let warp = site + .29 * vec2(sin(dot(site, vec2(2., 4.)) + t),
                                cos(dot(site, vec2(3., -2.)) - .7*t));
    let k = sin(dot(warp, vec2(19., 13.)) + t*.8);
    let l = sin(dot(warp, vec2(-12., 21.)) - t*.6);
    let m = sin(dot(warp, vec2(10., -15.)) + t*.4);
    let caustic = 1. - smoothstep(.025, .27, min(abs(k + .5*l), abs(l + .4*m)));
    color += vec3(.10, .32, .24) * caustic * exp(-column_depth*5.) * detail;
    color = mix(color, u.fog_color.rgb*.8 + vec3(.07, .18, .20), fresnel*.45);
    let sun = normalize(vec3(-.52, .79, .37));
    let glint = pow(max(dot(normal, normalize(eye + sun)), 0.), 48.);
    color += vec3(1., .92, .71) * glint * (.26 + .21*detail);

    let lace = .45 + .55*smoothstep(-.2, .7, sin(a*1.5 + sin(b)) + .32*cos(c));
    let signed_bank = (column_depth - .025 - .008*sin(a + t)) / .014;
    let foam = exp(-signed_bank*signed_bank)*lace*smoothstep(0., .008, column_depth)
        +.73*lace*eddy.z;
    color = mix(color, vec3(.73, .89, .84), foam*.64);
    color *= 1. + clamp(height_wake * .17 * wet, -.22, .28);
    color = mix(color, vec3(.76, .93, .89), clamp(foam_wake * wet * .30, 0., .62));
    color += vec3(.07, .11, .15) * water_conditions.z * detail *
             pow(max(0., sin(c*2. + b)*sin(a*3. - b)), 4.);
    color *= mix(.62, 1.05, clamp(water_conditions.w, 0., 1.));
    let alpha = smoothstep(0., .018, column_depth) * clamp(.25 + .44*column + .12*fresnel + .18*foam, 0., .84);
    return vec4(color, alpha);
}

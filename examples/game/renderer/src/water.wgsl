// The same weather and time drive every visible room. UV is a persistent
// phase in units of rooms; RGB is water depth (m), sea exposure, channel flow.


const WATER_TAU: f32 = 6.28318530718;

fn deform(position: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    // A stable waterline with moving shading keeps the very shallow shore
    // above the heightfield, including its clipped triangles.
    return position;
}

// A pair of stretched, bent caustic lattices. Their bright ridges converge
// into flowing cellular shapes under the shallows.
fn water_caustic(p: vec2<f32>, t: f32) -> f32 {
    let a = p + 0.58 * vec2(sin(dot(p, vec2(3.0, 5.0)) + t * 0.47),
                           sin(dot(p, vec2(4.0, -2.0)) - t * 0.61));
    let j = sin(dot(a, vec2(17.0, 10.0)) + t * 0.80);
    let k = sin(dot(a, vec2(-9.0, 20.0)) - t * 0.56);
    let l = sin(dot(a, vec2(8.0, -14.0)) + t * 0.28);
    let network = min(abs(j + 0.64 * k + 0.28*l), abs(k + 0.55 * l - 0.23*j));
    return pow(1.0 - smoothstep(0.025, 0.33, network), 1.7);
}

// One repeating, expanding rain ring per small cell, with a random start
// phase. Larger rings cross their cell borders through the neighbour samples.
fn water_ring(cell: vec2<f32>, p: vec2<f32>, t: f32) -> f32 {
    let periodic = cell - floor(cell / 640.0) * 640.0;
    let key = fract(sin(dot(periodic, vec2(127.1, 311.7))) * 43758.5453);
    let other = fract(sin(dot(periodic, vec2(269.5, 183.3))) * 43758.5453);
    let centre = cell + vec2(0.22 + 0.56 * key, 0.22 + 0.56 * other);
    let age = fract(t * 1.55 + key);
    let distance = length(p - centre);
    let radius = age * 0.43;
    return (1.0 - smoothstep(0.016, 0.055, abs(distance - radius))) *
        smoothstep(0.02, 0.13, age) * (1.0 - age);
}

fn shade(surface: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let t = climate.field.x;
    let wind = clamp(climate.field.y, 0.0, 1.0);
    let rain = clamp(climate.field.z, 0.0, 1.0);
    let daylight = clamp(climate.field.w, 0.0, 1.0);
    let depth = surface.color.r;
    let sea = surface.color.g;
    let flow = surface.color.b;
    let p = surface.uv * WATER_TAU;
    let wave_speed = climate.ground.z;
    let travel = climate.ground.y;
    let a = dot(p, vec2(11.0, 7.0)) - travel * 2.3;
    let b = dot(p, vec2(-5.0, 17.0)) + travel * 3.2;
    let c = dot(p, vec2(30.0, -21.0)) + travel * 4.8;
    let swell = sin(dot(p, vec2(3.0, 2.0)) - travel * 0.8);
    let strength = 0.04 + 0.08 * wind + 0.05 * sea;
    let n = normalize(vec3(strength * (cos(a) + 0.5 * cos(b) + 0.25 * cos(c)),
                           1.0,
                           strength * (sin(b) - 0.45 * cos(a) + 0.33 * sin(c))));
    let eye = normalize(u.camera.xyz - surface.position);
    let fresnel = pow(1.0 - clamp(dot(eye, n), 0.0, 1.0), 3.2);
    let sun = normalize(vec3(-0.82, 0.53, -0.58));
    let half_vector = normalize(eye + sun);
    let glint = pow(max(dot(n, half_vector), 0.0), 95.0);
    let gloss = pow(max(dot(n, half_vector), 0.0), 18.0);

    // Mineral sand gives way to luminous cyan and then a deep jade/blue sea.
    let shallows = vec3(0.16, 0.58, 0.44);
    let lagoon = vec3(0.012, 0.41, 0.49);
    let open_sea = vec3(0.008, 0.14, 0.24);
    let saturation = smoothstep(0.04, 0.22, depth);
    let open_depth = smoothstep(0.16, 0.47, depth) * sea;
    var color = mix(shallows, lagoon, saturation);
    color = mix(color, open_sea, open_depth * 0.94);
    color *= 1.0 + 0.13 * swell + 0.09 * sin(a) + 0.065 * sin(b);

    let bends = vec2(sin(b+sin(a)),cos(c+sin(b)));
    let refracted = water_caustic(p + .043*bends + vec2(t * flow * 0.045, -t * flow * 0.025), t);
    let caustic_strength = smoothstep(0.007, 0.045, depth) * (1.0 - smoothstep(0.11, 0.36, depth));
    let distance_fade = 1.0 - smoothstep(22.0, 46.0, length(surface.view_position));
    color += vec3(0.37, 0.70, 0.46) * refracted * caustic_strength * distance_fade * 0.26;
    // Narrow, broken cream foam lines at the advancing and retreating edge.
    // A second transparent film sits on the immediately adjacent wet sand.
    let tide = 0.007 * sin(a * 0.5 + t * 0.8) + 0.004 * sin(b + t);
    let shore = smoothstep(0.005, 0.018, depth) * (1.0 - smoothstep(0.045, 0.078, depth + tide));
    let lace = smoothstep(-0.45, 0.5, sin(a * 1.5 + sin(b)) + 0.35 * sin(c));
    // Re-evaluate the analytic swash at earlier times. A broken band of
    // spent foam trails the incoming wave and survives a room rebuild.
    let runup = a * 0.5 + t * 0.8;
    let old = 0.007 * sin(runup + 0.52*(wave_speed*1.15 - 0.8))
            + 0.004 * sin(b + t - 0.52*(wave_speed*3.2 + 1.0));
    let residual = smoothstep(0.01, 0.04, depth) * (1.0-smoothstep(0.045, 0.088, depth+old));
    let foam = max(shore * (0.28 + 0.72 * lace), 0.43 * residual);
    let crest = smoothstep(0.76, 0.98, sin(a + 0.65 * sin(b))) *
        smoothstep(0.45, 0.91, swell) * sea * wind;
    color = mix(color, vec3(0.68, 0.89, 0.77), clamp(foam * 0.72 + crest * 0.20, 0.0, 1.0));
    color = mix(color, vec3(0.24, 0.49, 0.59), fresnel * 0.46);
    color += vec3(1.0, 0.88, 0.66) * (glint * 0.78 + gloss * 0.07) * (0.2 + 0.8 * daylight);

    // Rain rings remain anchored in world space as the camera crosses rooms.
    let rain_p = surface.uv * 20.0;
    let cell = floor(rain_p);
    let ripple = water_ring(cell, rain_p, t) +
        water_ring(cell + vec2(1.0, 0.0), rain_p, t) +
        water_ring(cell + vec2(0.0, 1.0), rain_p, t) +
        water_ring(cell - vec2(1.0, 0.0), rain_p, t) +
        water_ring(cell - vec2(0.0, 1.0), rain_p, t);
    color += rain * ripple * distance_fade * vec3(0.31, 0.50, 0.55);
    color *= mix(0.48, 1.0, daylight) * (1.0 - 0.16 * rain);

    let film = smoothstep(0.0, 0.025, depth);
    // Rime grows in the shallows first and leaves faster channels open.
    let fracture = dot(p,vec2(16.,-7.))+1.3*sin(dot(p,vec2(-3.,17.)))+.35*sin(dot(p,vec2(29.,13.)));
    let freeze = climate.ground.x - depth*1.85 - flow*.29 + .06*sin(fracture);
    let ice = (1.-sea)*smoothstep(.32,.74,freeze);
    let veins = smoothstep(.92,1.,cos(fracture));
    color = mix(color, vec3(.46,.71,.8)+vec3(.28,.21,.14)*veins,ice);
    let alpha = film * (0.49 + 0.40 * saturation + 0.10 * fresnel + 0.14 * foam + .36 * ice);
    return vec4(color, clamp(alpha, 0.0, 0.96) * base.a);
}

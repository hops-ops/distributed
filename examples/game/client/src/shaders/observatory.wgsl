// A black hole of radius 1. Light bends on the way in, so the far side of the
// disk appears above and below the shadow. Nothing here is a painted ring.
const INNER = 2.7;
const OUTER = 10.;

fn sky(d: vec3f) -> vec3f {
	let warp = fbm3(d * 2.3 + 4., 3);
	let cloud = fbm3(d * 3.1 + warp * 2.2, 5);
	let lanes = smoothstep(.36, .62, fbm3(d * 4.7 + warp * 3. + 9., 4));
	let band = exp(-pow(dot(d, normalize(vec3f(.42, .82, .30))) * 1.9, 2.));
	let gas = pow(smoothstep(.30, .78, cloud), 1.7) * (1. - .8 * lanes);
	let hue = mix(vec3f(.035, .10, .26), vec3f(.34, .085, .16), smoothstep(.36, .62, warp));
	return stars(d) * (.7 + 1.3 * band) + hue * gas * (.25 + 1.5 * band);
}
// `blur`: how much radius one pixel covers. Finer rings fade to their average.
fn gas(r: f32, angle: f32, age: f32, blur: f32) -> f32 {
	// Inner orbits are faster, which shears the gas into arcs.
	let a = angle - age * 6.5 * pow(r, -1.5);
	let ring = vec3f(cos(a), sin(a), 0.);
	let broad = noise3(ring * 1.8 + vec3f(0., 0., r * 1.5));
	let arcs = mix(noise3(ring * 3.1 + vec3f(0., 0., r * 5.2)), .5, smoothstep(.06, .16, blur));
	let threads = mix(noise3(ring * 5.3 + vec3f(3., 0., r * 13.)), .5, smoothstep(.025, .07, blur));
	return broad * .42 + arcs * .35 + threads * .23;
}
fn heat_color(heat: f32) -> vec3f {
	return mix(mix(vec3f(.55, .045, .008), vec3f(1., .34, .07), smoothstep(.05, .42, heat)), vec3f(1., .90, .78), smoothstep(.35, 1.15, heat));
}
fn disk(p: vec3f, d: vec3f, blur: f32) -> vec4f {
	let r = length(p.xz);
	if (r < INNER || r > OUTER) { return vec4f(0.); }
	let angle = atan2(p.z, p.x);
	// Restart the shear before it winds too tight, crossfading two copies.
	let t = u.time / 11.;
	let blend = abs(fract(t) * 2. - 1.);
	let n = mix(gas(r, angle, fract(t) * 11., blur), gas(r, angle, fract(t + .5) * 11. + 40., blur), blend);
	let edge = smoothstep(INNER, INNER + .35, r) * pow(smoothstep(OUTER, OUTER - 6.5, r), 1.4);
	let along = vec3f(-p.z, 0., p.x) / r * .60 * sqrt(INNER / r);
	let boost = pow(1. / (1. + dot(along, d)), 2.8); // the approaching side is brighter
	let heat = pow(INNER / r, 1.6) * boost;
	let density = edge * mix(pow(smoothstep(.26, .72, n), 1.5), .42, smoothstep(.05, .5, blur));
	return vec4f(heat_color(heat) * heat * 2.1 / (1. + heat * .42) * density, clamp(density * 1.15, 0., .96));
}
fn image(uv: vec2f) -> vec3f {
	let yaw = u.look.x + u.time * .025;
	let pitch = clamp(.115 - u.look.y, -1.4, 1.4);
	let back = vec3f(-sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch));
	let right = normalize(cross(vec3f(0., 1., 0.), -back));
	let up = cross(-back, right);
	// Off center and tilted: a camera drifting past, not a diagram.
	let q = turn(.20) * (uv - vec2f(.16, .02));
	var p = back * 13.;
	var d = normalize(right * q.x + up * q.y - back * 1.5);
	let c = cross(p, d);
	let spin = dot(c, c);
	// Where the ray meets the disk, first from one side, then the other.
	var at = array<vec3f, 2>(vec3f(0.), vec3f(0.));
	var facing = array<vec3f, 2>(d, d);
	var crossings = 0;
	var haze = vec3f(0.);
	var escaped = 1.;
	for (var i = 0; i < 230; i++) {
		let r = length(p);
		if (r < 1.) { escaped = 0.; break; }
		if (r > 22. && dot(p, d) > 0.) { break; }
		let dt = clamp((r - .75) * .075, .012, .8);
		// Half a kick, a drift, half a kick: keeps grazing orbits stable.
		let kick = d - 1.5 * spin * p / pow(r, 5.) * dt * .5;
		let next = p + kick * dt;
		d = kick - 1.5 * spin * next / pow(length(next), 5.) * dt * .5;
		if (p.y * next.y < 0. && crossings < 2) {
			at[crossings] = mix(p, next, p.y / (p.y - next.y));
			facing[crossings] = normalize(d);
			crossings++;
		}
		// Thin hot haze above and below the disk.
		let flat_ = length(next.xz);
		haze += pow(.45, f32(crossings)) * heat_color(pow(INNER / max(flat_, INNER), 1.3)) * dt * .030 * exp(-abs(next.y) * 3.2) * smoothstep(INNER - .5, INNER + .6, flat_) * smoothstep(OUTER, 3.5, flat_);
		p = next;
	}
	var light = haze;
	var clear = 1.;
	for (var k = 0; k < 2; k++) {
		let hit = disk(at[k], facing[k], fwidth(length(at[k].xz)));
		light += clear * hit.rgb;
		clear *= 1. - hit.a;
	}
	// Rays with exactly this miss distance circle forever: the photon ring.
	let miss = sqrt(spin) - 2.62;
	let doppler = .30 + .70 * smoothstep(1.4, -1.4, q.x / .3);
	let halo = vec3f(1., .74, .48) * doppler * (exp(-miss * miss * 2600.) * 1.9 + exp(-abs(miss) * 14.) * .10);
	return light + clear * (halo + escaped * sky(normalize(d)) * smoothstep(-.02, .35, miss));
}

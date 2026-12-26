// One distance function, no meshes. Space repeats forever, and the same cut is
// made again at a third of the size, four times over.
fn carve(q: vec3f) -> vec2f { // distance, and closeness to a carved rim
	let p = q - 4. * round(q / 4.);
	let cube = abs(p) - 2.02;
	var d = max(cube.x, max(cube.y, cube.z));
	var rim = 1e3;
	var s = .5;
	for (var i = 0; i < 4; i++) {
		let a = (p * s) - 2. * floor(p * s * .5) - 1.;
		s *= 3.;
		let r = abs(1. - 3. * abs(a));
		let open = min(max(r.x, r.y), min(max(r.y, r.z), max(r.z, r.x)));
		let c = (open - 1.) / s;
		// The last level is engraved rather than cut through.
		if (i == 3) { d = max(d, min(c, d + .010)); } else { d = max(d, c); }
		if (i == 1 || i == 2) { rim = min(rim, abs(c) * f32(3 - i)); }
	}
	return vec2f(d, rim);
}
// Fluted columns down both sides of the hall.
fn columns(q: vec3f) -> f32 {
	let p = vec3f(abs(q.x) - .53, q.y, q.z - 1.3333 * round(q.z / 1.3333));
	let r = length(p.xz);
	let flute = .006 * abs(sin(atan2(p.z, p.x) * 8.));
	let end = .667 - abs(p.y);
	let flare = .035 * exp(-end * 26.) + .020 * smoothstep(.12, .10, end) + .012 * smoothstep(.02, .0, abs(end - .16));
	return max((r - .062 - flare + flute * smoothstep(.12, .16, end)) * .8, -end);
}
fn scene(p: vec3f) -> f32 { return min(carve(p).x, columns(p)); }
fn normal(p: vec3f) -> vec3f {
	let e = vec2f(1., -1.) * .0011;
	return normalize(e.xyy * scene(p + e.xyy) + e.yyx * scene(p + e.yyx) + e.yxy * scene(p + e.yxy) + e.xxx * scene(p + e.xxx));
}
fn lamp(k: f32) -> vec3f { return vec3f(sin(k * 2.4 + u.time * .3) * .12, .30 + .05 * sin(u.time * .8 + k), k * 2.667 + 1.3333); }
fn reach(eye: vec3f, d: vec3f, far: f32, steps: i32) -> f32 {
	var t = .02;
	for (var i = 0; i < steps; i++) {
		let h = scene(eye + d * t);
		if (h < .0006 * t + .0002) { return t; }
		t += h * .85;
		if (t > far) { break; }
	}
	return -1.;
}
const HAZE = vec3f(.030, .055, .085);
fn lit(p: vec3f, d: vec3f, full: bool) -> vec3f {
	let n = normal(p);
	let column = columns(p) < carve(p).x;
	// Measured just inside the stone, where only a nearby opening is close.
	let rim = carve(p - n * .035).y;
	var ao = 0.;
	for (var i = 1; i < 6; i++) {
		let h = f32(i) * .05;
		ao += (h - scene(p + n * h)) * pow(.72, f32(i));
	}
	let open = clamp(1. - ao * 4., 0., 1.);
	let end = .667 - abs(p.y);
	let gold = select(smoothstep(.015, .011, rim), smoothstep(.17, .165, end) * smoothstep(.10, .105, end) + smoothstep(.03, .025, end), column);
	// Veins run one way through the block, bent by slow turbulence.
	let flow = dot(p, vec3f(2.2, 1.7, 1.2)) + fbm3(p * 1.9, 4) * 5.;
	let vein = pow(1. - abs(sin(flow)), 16.) * smoothstep(.22, .55, noise3(p * 1.6)) + .5 * pow(1. - abs(sin(flow * 2.7 + fbm3(p * 4.6, 3) * 5.)), 20.) * smoothstep(.3, .6, noise3(p * 2.3 + 9.));
	let marble = mix(vec3f(.030, .042, .056), vec3f(.50, .52, .48), clamp(vein * .8, 0., 1.)) + .03 * noise3(p * 30.);
	let albedo = mix(marble, vec3f(1., .58, .18), gold);
	// Cold light from the open halls to the sides, warm light from the lamps.
	var c = albedo * vec3f(.12, .33, .50) * open * open * (.35 + .65 * abs(n.x) + .3 * n.y);
	let first = floor((p.z) / 2.667);
	for (var k = 0; k < 2; k++) {
		let at = lamp(first + f32(k) - select(0., 1., fract(p.z / 2.667) < .5) * 0.);
		let to = at - p;
		let l = normalize(to);
		var shade = 1.;
		if (full) {
			var s = .015;
			for (var i = 0; i < 18; i++) {
				let h = scene(p + n * .003 + l * s);
				shade = min(shade, 12. * h / s);
				s += clamp(h, .015, .25);
				if (h < .0004 || s > length(to)) { break; }
			}
			shade = clamp(shade, 0., 1.);
		}
		let fall = .95 / (.14 + dot(to, to));
		let spec = pow(max(dot(reflect(d, n), l), 0.), mix(30., 46., gold)) * mix(.5, 2.6, gold);
		c += (albedo * max(dot(n, l), 0.) * 1.05 + mix(vec3f(1.), vec3f(1., .72, .35), gold) * spec) * vec3f(1., .56, .22) * shade * fall;
	}
	return c;
}
fn lamps(eye: vec3f, d: vec3f, far: f32) -> vec3f {
	var sum = vec3f(0.);
	let first = floor(eye.z / 2.667);
	for (var k = 0; k < 6; k++) {
		let to = lamp(first + f32(k)) - eye;
		let along = dot(to, d);
		let gap = length(to - d * along);
		if (along > 0. && along < far + .05) { sum += vec3f(1., .60, .25) * (smoothstep(.030, .022, gap) * 9. + .0030 / (gap * gap + .003)) * exp(-along * .12); }
	}
	return sum;
}
fn image(uv: vec2f) -> vec3f {
	let z = u.time * .42;
	let eye = vec3f(sin(u.time * .17) * .16, -.18 + sin(u.time * .23) * .06, z);
	let d = ray(uv, u.look.x + sin(u.time * .11) * .22, u.look.y + .06 + sin(u.time * .09) * .10, 1.05);
	let t = reach(eye, d, 24., 140);
	var c = HAZE;
	if (t > 0.) {
		let p = eye + d * t;
		c = lit(p, d, true);
		// A polished floor.
		if (p.y < -.60 && abs(p.x) < .67) {
			let r = normalize(vec3f(d.x, -d.y, d.z) + (vec3f(noise(p.xz * 40.), 0., noise(p.xz * 40. + 7.)) - .5) * vec3f(.02, 0., .02));
			let s = reach(p + vec3f(0., .004, 0.), r, 12., 60);
			var seen = HAZE;
			if (s > 0.) { seen = mix(HAZE, lit(p + r * s, r, false), exp(-s * s * .02)); }
			c = mix(c, seen + lamps(p, r, select(12., s, s > 0.)), .12 + .75 * pow(1. + d.y, 3.));
		}
		c = mix(HAZE, c, exp(-t * t * .011));
	}
	return c + lamps(eye, d, select(24., t, t > 0.));
}

// Curtains sampled through a slab of sky, over snow and a frozen lake that
// reflects them. The same light falls on the ground.
const EYE = vec3f(0., 1.7, 0.);
const CAMP = vec3f(5.2, .42, 20.);

fn curtain(p: vec2f) -> f32 {
	let t = u.time * .05;
	let quiet = smoothstep(.22, .62, noise(p * .013 + t));
	if (quiet == 0.) { return 0.; }
	let bend = vec2f(fbm(p * .035 + t, 2), fbm(p * .035 + vec2f(7., 3. - t), 2)) - .40;
	let q = p + bend * 34.;
	let ridge = 1. - abs(noise(vec2f(q.x * .022, q.y * .055 + t * 1.4)) * 2. - 1.);
	if (ridge < .66) { return 0.; } // too faint to see
	let rays = .30 + .55 * noise(vec2f(q.x * .55 + t * 6., q.y * .05)) + .45 * pow(noise(vec2f(q.x * 1.9 - t * 9., q.y * .08)), 2.);
	return pow(ridge, 13.) * rays * quiet;
}
fn sky(d: vec3f, samples: i32) -> vec3f {
	var c = mix(vec3f(.012, .034, .060), vec3f(.002, .006, .020), smoothstep(0., .6, d.y)) + stars(d) * smoothstep(0., .2, d.y);
	if (d.y < .015) { return c; }
	var glow = vec3f(0.);
	// An even dither: neighbors sample between each other's layers.
	let px = d.xy / max(d.z, .2) * 700.;
	let jitter = .15 + .7 * fract(52.9829 * fract(dot(floor(px), vec2f(.06711, .00584))));
	for (var i = 0; i < samples; i++) {
		// Samples crowd toward the hem, where the light changes fastest.
		let s = (f32(i) + jitter) / f32(samples);
		let h = s * s;
		let p = d.xz * (22. + h * 28.) / (d.y + .08);
		let tint = mix(mix(vec3f(.10, 1., .36), vec3f(.04, .52, .72), smoothstep(.12, .5, h)), vec3f(.80, .08, .55), smoothstep(.38, .92, h));
		// A crisp lower hem, then a long fade upward.
		glow += tint * curtain(p) * smoothstep(0., .045, h) * (exp(-h * 3.0) + .9 * exp(-h * 22.)) * 2. * s;
	}
	return c + glow * 11.5 / f32(samples) * smoothstep(.015, .20, d.y);
}
fn land(p: vec2f) -> f32 { return terrain(p, 9); }
fn terrain(p: vec2f, octaves: i32) -> f32 {
	let r = length(p * vec2f(.8, 1.));
	let far = smoothstep(34., 105., r);
	var h = fbm(p * .16, 3) * 1.7 * smoothstep(15., 34., r) + mix(-.60, .16, smoothstep(13.5, 18., r + 3. * noise(p * .22)));
	if (far > 0.) { h += eroded(p * .023 + 3.1, octaves) * 34. * far; }
	// A flat shelf for the camp.
	return mix(CAMP.y, h, smoothstep(1.3, 5., length(p - CAMP.xz)));
}
fn trace(from_: vec3f, d: vec3f) -> f32 {
	if (d.y > .42) { return -1.; } // over every summit
	var t = .4;
	var before = 0.;
	for (var i = 0; i < 130; i++) {
		let p = from_ + d * t;
		let gap = p.y - terrain(p.xz, 5);
		if (gap < 0.) {
			// Overshot: close in on the surface between the last two samples.
			var near = before;
			for (var k = 0; k < 7; k++) {
				let mid = (near + t) * .5;
				let m = from_ + d * mid;
				if (m.y < land(m.xz)) { t = mid; } else { near = mid; }
			}
			return t;
		}
		before = t;
		t += max(gap * .45, .011 * t);
		if (t > 190. || p.y > 24.) { return -1.; }
	}
	return -1.;
}
// Spruce seen as flat cutouts standing on the shore: distance or -1, and how
// much snow the bough that was hit carries.
fn spruce(from_: vec3f, d: vec3f) -> vec2f {
	if (d.z < .05) { return vec2f(-1.); }
	for (var row = 0; row < 8; row++) {
		let k = f32(row);
		let z = 21. + k * 2.7;
		let t = (z - from_.z) / d.z;
		let p = from_ + d * t;
		if (p.y > 13.) { continue; }
		// They stand in groups; between them the mountains show.
		let grove = smoothstep(.46, .66, noise(vec2f(p.x * .13 + 1.7, k * .16)));
		for (var side = 0; side < 2; side++) {
			let cell = floor(p.x / 2.1 + .5 * f32(side));
			let key = vec2f(cell + f32(side) * 57., k);
			let x0 = (cell + .5 - .5 * f32(side)) * 2.1 + (hash(key + 20.) - .5) * 1.1;
			if (hash(key) > .10 + grove * .85 || length(vec2f(x0, z) - CAMP.xz) < 2.8) { continue; }
			let tall = (2.2 + 5.6 * pow(hash(key + 9.), 1.5)) * (.55 + .6 * grove);
			let root = land(vec2f(x0, z));
			if (root < .05) { continue; }
			let up = (p.y - root + .1) / tall;
			if (up < 0. || up > 1.) { continue; }
			let x = p.x - x0 - (hash(key + 31.) - .5) * .05 * up * tall;
			// Drooping boughs: each tier is widest at its lower edge.
			let half_ = tall * (.17 + .06 * hash(key + 41.));
			let reach = abs(x) / half_;
			let line = up * (6. + tall * 1.3) + reach * .9 + hash(key + 5.) * 4. + .35 * step(0., x);
			let tier = fract(line);
			let bough = .62 + .38 * hash(vec2f(floor(line), key.x + step(0., x)));
			let wide = pow(1. - up, .92) * bough * mix(1., .52, tier) + .05 * (noise(vec2f(x * 14., p.y * 14.)) - .5);
			if (reach < wide || abs(x) < .035 * (1. - up)) {
				return vec2f(t, smoothstep(.55, .85, tier) * smoothstep(.10, .5, reach) * (.5 + .5 * smoothstep(.4, -.8, x / half_)));
			}
		}
	}
	return vec2f(-1.);
}
fn tent(p: vec3f) -> f32 {
	let q = p - CAMP;
	let r = length(q.xz);
	return max(r * .80 + q.y * .60 - .86, -q.y - .1);
}
fn snow(p: vec3f, t: f32) -> vec3f {
	let e = .03 + t * .003;
	let h = land(p.xz);
	let n = normalize(vec3f(h - land(p.xz + vec2f(e, 0.)), e, h - land(p.xz + vec2f(0., e))));
	let pulse = .75 + .25 * sin(u.time * .3 + p.x * .03);
	let rock = smoothstep(.74, .58, n.y + .10 * (noise(p.xz * .9) - .5));
	let albedo = mix(vec3f(.80, .89, 1.), vec3f(.045, .052, .07), rock);
	let light = vec3f(.020, .145, .090) * pulse * (n.y * .6 + .1) + vec3f(.17, .25, .43) * max(dot(n, normalize(vec3f(-.65, .42, -.25))), 0.) + vec3f(.012, .022, .040);
	let glint = step(.9965, hash(floor(p.xz * 42.))) * smoothstep(14., 2., t) * .5;
	let to = CAMP + vec3f(0., .5, 0.) - p;
	let warm = vec3f(1., .42, .12) * .9 * max(dot(n, normalize(to)) + .25, 0.) / (.6 + dot(to, to));
	return mix(vec3f(.014, .042, .058), albedo * (light + warm) + glint * vec3f(.5, 1., .8), exp(-t * .0075));
}
// `t`: what `trace` found along this ray.
fn world(from_: vec3f, d: vec3f, t: f32, samples: i32) -> vec3f {
	let reach = select(400., t, t > 0.);
	// The camp: one warm thing, to give the cold a scale.
	var s = max(length(CAMP - from_) - 3., 0.);
	for (var i = 0; i < 40; i++) {
		let h = tent(from_ + d * s);
		if (h < .004) { break; }
		s += h * .9;
		if (s > min(reach, 40.)) { s = 1e4; break; }
	}
	let tree = spruce(from_, d);
	if (s < reach && (tree.x < 0. || s < tree.x)) {
		let q = from_ + d * s - CAMP;
		let seam = smoothstep(.03, .0, abs(fract(atan2(q.z, q.x) / TAU * 8.) - .5) * length(q.xz));
		let flicker = .9 + .1 * noise(vec2f(u.time * 3., 1.));
		return vec3f(1.6, .56, .13) * flicker * exp(-pow(q.y - .35, 2.) * 1.3) * (1. - .6 * seam) + vec3f(.02, .05, .05);
	}
	if (tree.x > 0. && tree.x < reach) {
		let p = from_ + d * tree.x;
		let to = CAMP + vec3f(0., .5, 0.) - p;
		let bough = mix(vec3f(.003, .009, .011), vec3f(.050, .105, .125), tree.y) + vec3f(1., .42, .12) * .10 / (.8 + dot(to, to));
		return mix(vec3f(.014, .042, .058), bough, exp(-tree.x * .0075));
	}
	if (t > 0.) { return snow(from_ + d * t, t); }
	return sky(d, samples);
}
fn image(uv: vec2f) -> vec3f {
	let d = ray(uv, u.look.x, u.look.y + .17, 1.25);
	let t = trace(EYE, d);
	let lake = select(-1., -EYE.y / d.y, d.y < 0.);
	if (lake < 0. || (t > 0. && t < lake)) { return world(EYE, d, t, 64); }
	let p = EYE + d * lake;
	let tilt = (vec2f(noise(p.xz * 5.), noise(p.xz * 5. + 3.)) - .5) * .018;
	let r = normalize(vec3f(d.x + tilt.x, -d.y, d.z + tilt.y));
	// Look into the ice: fractures and frozen bubbles at several depths.
	var ice = vec3f(.003, .024, .036);
	let inside = refract(d, vec3f(0., 1., 0.), 1. / 1.31);
	for (var i = 3; i >= 0; i--) {
		let depth = f32(i) * .16;
		let q = p.xz + inside.xz / -inside.y * depth;
		let warp = q + (vec2f(noise(q * 1.1), noise(q * 1.1 + 9.)) - .5) * .8;
		let plate = cells(warp * (.34 + f32(i) * .13) + f32(i) * 7.);
		let line = smoothstep(.020 + lake * .0016, .0, plate.y) * (.35 + .65 * noise(q * 2.3));
		let bubble = cells(q * 2.6 + f32(i) * 13.);
		let disk_ = smoothstep(.20, .17, bubble.x) * step(.60, bubble.z) * step(.45, noise(q * .5 + 20.));
		ice = mix(ice, vec3f(.10, .34, .34), clamp(line * .75 + disk_ * .30, 0., 1.) * exp(-depth * 2.4) * exp(-lake * .035));
	}
	let above = p + vec3f(0., .02, 0.);
	let shine = .10 + .90 * pow(1. + d.y, 4.5);
	let powder = smoothstep(.53, .70, fbm(p.xz * vec2f(.22, .55) + 2., 5)) * .7;
	return mix(mix(ice, world(above, r, trace(above, r), 30), shine), vec3f(.075, .19, .19) * (.7 + .5 * noise(p.xz * 7.)), powder);
}

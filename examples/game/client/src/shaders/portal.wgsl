// Each arch is a real opening: a ray that passes through it continues in the
// next world. You walk through without a cut, because the view already was it.
const GAP = 13.;
const ARCH = vec2f(1.25, 1.55); // half width, height of the straight sides

struct Look { low: vec3f, high: vec3f, ground: vec3f, accent: vec3f, sun: vec3f, sunlight: vec3f }
fn look_of(k: i32) -> Look {
	switch ((k % 5 + 5) % 5) {
		case 0: { return Look(vec3f(.62, .70, .72), vec3f(.055, .19, .50), vec3f(.075, .19, .022), vec3f(.95, .22, .40), vec3f(-.44, .31, .74), vec3f(2.5, 1.75, 1.05)); }
		case 1: { return Look(vec3f(.98, .52, .25), vec3f(.32, .16, .32), vec3f(.55, .16, .06), vec3f(1., .42, .10), vec3f(-.6, .28, .7), vec3f(2.4, 1.1, .5)); }
		case 2: { return Look(vec3f(.05, .16, .24), vec3f(.005, .012, .05), vec3f(.55, .72, .90), vec3f(.15, .9, .75), vec3f(.4, .5, .6), vec3f(.35, .5, .8)); }
		case 3: { return Look(vec3f(.55, .18, .55), vec3f(.08, .03, .20), vec3f(.07, .22, .26), vec3f(.25, 1., .85), vec3f(-.4, .45, .7), vec3f(1., .6, .95)); }
		default: { return Look(vec3f(.98, .78, .62), vec3f(.36, .55, .66), vec3f(.75, .62, .40), vec3f(.95, .85, .60), vec3f(.55, .30, .7), vec3f(1.6, 1.1, .7)); }
	}
}
fn land(p: vec2f, k: i32) -> f32 {
	let kind = (k % 5 + 5) % 5;
	let aside = smoothstep(2.2, 11., abs(p.x));
	let q = p + f32(kind) * 41.;
	var h = fbm(q * .10, 4) * 5.;
	if (kind == 1) { h = floor(fbm(q * .06, 4) * 9.) * 1.5 + fbm(q * .6, 2) * .5; }
	if (kind == 2) { h = pow(1. - abs(fbm(q * .05, 5) * 2. - .95), 3.) * 11.; }
	if (kind == 3) { h = pow(noise(q * .24), 3.) * 11.; }
	if (kind == 4) { h = (1. - abs(noise(q * vec2f(.13, .06)) * 2. - 1.)) * 3.4; }
	return h * aside + noise(p * 1.7) * .06 - .05;
}
fn sky(d: vec3f, k: i32) -> vec3f {
	let w = look_of(k);
	let kind = (k % 5 + 5) % 5;
	let s = max(dot(d, normalize(w.sun)), 0.);
	var c = mix(w.low, w.high, pow(clamp(d.y * 1.5, 0., 1.), .6));
	var veil = 0.;
	if (kind == 2 || kind == 3) { c += stars(d) * smoothstep(.05, .4, d.y); }
	if (kind == 2) {
		let band = d.xz / max(d.y + .12, .05);
		c += w.accent * pow(1. - abs(noise(band * .55 + u.time * .04) * 2. - 1.), 6.) * smoothstep(.05, .4, d.y) * .55;
	}
	if (kind == 3) {
		// A ringed planet.
		let o = vec3f(d.x - .30, d.y - .42, 0.) * 5.2;
		let ball = length(o.xy);
		let tilt = turn(.45) * o.xy;
		let r = length(tilt * vec2f(1., 3.6));
		if (d.z > 0.) {
			c = mix(c, vec3f(1., .62, .50) * (.25 + .9 * clamp(.5 - o.x * .6 + o.y * .4, 0., 1.)) * (.85 + .15 * sin(o.y * 14.)), smoothstep(1., .97, ball));
			c = mix(c, vec3f(1., .85, .72), smoothstep(1.35, 1.4, r) * smoothstep(2.1, 2.0, r) * (.35 + .4 * noise(vec2f(r * 16., 1.))) * select(1., step(1., ball), tilt.y > 0.));
		}
	}
	if (kind == 0 || kind == 4) {
		let q = d.xz / max(d.y + .1, .05) * .7 + u.time * .012;
		let puff = fbm(q + fbm(q * 2.3, 3) * .5, 6);
		let toward = normalize(w.sun).xz * .22;
		let depth = fbm(q + toward + fbm(q * 2.3, 3) * .5, 4);
		let body = mix(w.sunlight * .62, mix(w.low, w.high, .5) * .55, smoothstep(.36, .66, depth));
		veil = smoothstep(.46, .62, puff) * smoothstep(.02, .25, d.y) * .92;
		c = mix(c, body, veil);
	}
	return c + w.sunlight * (pow(s, 24.) * .16 + smoothstep(.99965, .9998, s) * 7. * (1. - .45 * veil) + pow(s, 260.) * .5);
}
fn shade(p: vec3f, d: vec3f, t: f32, k: i32) -> vec3f {
	let w = look_of(k);
	let kind = (k % 5 + 5) % 5;
	let e = .02 + t * .008;
	let h = land(p.xz, k);
	let n = normalize(vec3f(h - land(p.xz + vec2f(e, 0.), k), e, h - land(p.xz + vec2f(0., e), k)));
	var albedo = w.ground * (.65 + .6 * mix(.46, fbm(p.xz * 3.5, 4), smoothstep(50., 12., t)));
	var glow = vec3f(0.);
	let cell = floor(p.xz * 2.6);
	let spot = length(fract(p.xz * 2.6) - .3 - .4 * vec2f(hash(cell), hash(cell + 9.)));
	if (kind == 0) { let far_ = smoothstep(6., 12., t);
		albedo *= mix(.30 + .55 * noise(p.xz * vec2f(60., 22.)), .75 + .75 * mix(.5, noise(p.xz * 3.7), smoothstep(40., 14., t)) * noise(p.xz * .8), far_);
		albedo = mix(albedo, mix(w.accent, vec3f(1., .75, .12), step(.5, noise(p.xz * .3))) * .8, far_ * .5 * smoothstep(.45, .75, noise(p.xz * 1.1))); }
	if (kind == 1) { albedo *= .75 + .4 * sin(p.y * 7. + noise(p.xz) * 2.); }
	if (kind == 3) { glow = w.accent * (smoothstep(.20, .02, spot) * step(.62, hash(cell + 2.)) * (.6 + .4 * sin(u.time + hash(cell) * 9.)) + smoothstep(2., 7., p.y) * .35); }
	// Flagstones between the arches, worn into the turf.
	let slab = cells(p.xz * 1.9);
	let path = smoothstep(1.2, .85, abs(p.x) + noise(p.xz * 2.) * .35);
	let stone_ = mix(vec3f(.30, .27, .23), w.ground, .22) * (.45 + .75 * slab.z) * (.6 + .6 * fbm(p.xz * 9., 4));
	albedo = mix(albedo, mix(w.ground * .22, stone_, smoothstep(.03, .10, slab.y)), path * .95);
	let lit = max(dot(n, normalize(w.sun)), 0.);
	let c = albedo * (w.sunlight * lit + mix(w.low, w.high, .4) * (.45 + .3 * n.y)) + glow;
	return mix(sky(normalize(vec3f(d.x, max(d.y, .02), d.z)), k), c, exp(-t * .022));
}
fn opening(p: vec2f) -> f32 { // negative inside the arch
	return select(length(p - vec2f(0., ARCH.y)) - ARCH.x, abs(p.x) - ARCH.x, p.y < ARCH.y);
}
fn along_arch(p: vec2f) -> f32 { return select((1.5708 - abs(atan2(p.y - ARCH.y, abs(p.x)) - 1.5708) ) * 1.45 + ARCH.y, p.y, p.y < ARCH.y); }
fn frame_distance(p: vec3f, z: f32) -> f32 {
	let o = opening(p.xy);
	let ring = abs(o - .22) - .22;
	let joint = abs(fract(along_arch(p.xy) * 1.75) - .5) / 1.75;
	let groove = .022 * smoothstep(.035, .0, joint);
	let face = abs(p.z - z) - .27 + groove - .035 * smoothstep(.30, .33, o) * smoothstep(.44, .40, o);
	let key = max(max(abs(p.x) - .20 - (p.y - 2.9) * .12, abs(p.y - 3.05) - .34), abs(p.z - z) - .34);
	let foot = max(max(abs(abs(p.x) - 1.47) - .34, p.y - .22), abs(p.z - z) - .38);
	return max(min(min(max(ring + groove, face), key), foot), -p.y - .4) * .8;
}
fn stone(p: vec3f, z: f32, k: i32) -> vec3f {
	let e = vec2f(.004, 0.);
	let h = frame_distance(p, z);
	var n = normalize(vec3f(frame_distance(p + e.xyy, z), frame_distance(p + e.yxy, z), frame_distance(p + e.yyx, z)) - h);
	let grit = vec3f(noise(p.xy * 26.), noise(p.zy * 26. + 5.), noise(p.xz * 26. + 9.)) - .5;
	n = normalize(n + grit * .32);
	let w = look_of(k);
	let next = look_of(k + 1);
	let along = along_arch(p.xy);
	let block = floor(along * 1.75 + .5) + 40. * sign(p.x);
	let o = opening(p.xy);
	// One carved sign per block: a few strokes on a three by three grid.
	let g = vec2f(fract(along * 1.75 + .5) - .5, (o - .20) * 2.2) * 3.2;
	var sign_ = 9.;
	for (var i = 0; i < 4; i++) {
		let a = floor(vec2f(hash(vec2f(block, f32(i))), hash(vec2f(block + 3., f32(i)))) * 2.99) - 1.;
		let b = floor(vec2f(hash(vec2f(block + 7., f32(i))), hash(vec2f(block + 11., f32(i)))) * 2.99) - 1.;
		let ab = b * .55 - a * .55;
		let pa = g - a * .55;
		sign_ = min(sign_, length(pa - ab * clamp(dot(pa, ab) / max(dot(ab, ab), .001), 0., 1.)));
	}
	let rune = (smoothstep(.10, .05, sign_) + .25 * exp(-sign_ * 7.)) * step(.5, abs(n.z)) * step(abs(o - .20), .19);
	let rim = exp(-max(o, 0.) * 17.);
	let moss = smoothstep(.42, .62, fbm(p.xy * 2.6 + p.z, 4) + .22 * n.y - .05);
	let albedo = mix(vec3f(.25, .235, .215) * (.45 + .8 * fbm(vec2f(along * 5., p.z * 5. + p.x), 5)) * (.75 + .4 * hash(vec2f(block, 2.))), w.ground * .7, moss * .75);
	let pulse = .55 + .45 * sin(u.time * 1.6 - along * 2.2);
	return albedo * (w.sunlight * max(dot(n, normalize(w.sun)), 0.) + mix(w.low, w.high, .5) * (.42 + .3 * n.y))
		+ next.accent * (rune * 1.5 * pulse + rim * .55 + .10 * exp(-abs(p.z - z) * 2.));
}
// Grass: rows across the view, nearest first, but every blade stands at its
// own depth within its row. Rows follow x or z, whichever faces the view.
// Returns distance, height up the blade, hue.
const ROW = .22;
fn blades(eye_: vec3f, d_: vec3f, reach: f32, k: i32) -> vec3f {
	let kind = (k % 5 + 5) % 5;
	if (kind == 1 || kind == 2) { return vec3f(-1.); }
	let flip = abs(d_.x) > abs(d_.z);
	let eye = select(eye_, eye_.zyx, flip);
	let d = select(d_, d_.zyx, flip);
	let way = sign(d.z);
	let first = floor(eye.z / ROW);
	for (var i = 0; i < 46; i++) {
		let row = first + f32(i) * way;
		let mid = eye + d * max(((row + .5) * ROW - eye.z) / d.z, .1);
		if ((abs(f32(i)) - 1.) * ROW > reach * abs(d.z)) { break; }
		if (mid.y > 5.8 || mid.y - land(select(mid.xz, mid.zx, flip), k) > .80) { continue; }
		var best = vec3f(1e3, 0., 0.);
		for (var layer = 0; layer < 3; layer++) {
			let shift = f32(layer) * 3.7 + row * 1.37;
			let id = floor(mid.x * 24. + shift);
			let key = vec2f(id, row + f32(layer) * 57.);
			let t = ((row + hash(key + 13.)) * ROW - eye.z) / d.z;
			if (t < .3 || t > best.x) { continue; }
			let p = eye + d * t;
			let at = select(p.xz, p.zx, flip);
			let side = abs(at.x) + noise(at * 2.) * .35;
			if (side < .95) { continue; }
			let tall = (.16 + .34 * hash(key)) * smoothstep(.95, 1.9, side) * (.55 + .9 * noise(at * .7)) + .05;
			let up = (p.y - land(at, k)) / tall;
			if (up > 1.2 || up < 0.) { continue; }
			let gust = noise(vec2f(at.x * .5 + u.time * .9, at.y * .4)) - .4;
			let bend = ((hash(key + 3.) - .5) * 1.7 + gust * 1.3) * up * up * tall * .55;
			let x = p.x - (id + .5 - shift) / 24. - bend;
			let flower = step(.955, hash(key + 6.)) * step(.42, noise(at * vec2f(.6, .5)));
			let head = length(vec2f(x, (up - 1.) * tall));
			let petal = .021 + .012 * abs(sin(atan2(up - 1., x * 4.) * 2.5));
			if (flower > .5 && head < petal) { best = vec3f(t, 2. + step(head, .008), hash(key + 8.)); continue; }
			if (up < 1. && abs(x) < .0125 * (1. - up * up) + .0012 * t) { best = vec3f(t, up, hash(key + 9.)); }
		}
		if (best.x < reach) { return best; }
	}
	return vec3f(-1.);
}
fn meadow(hit: vec3f, p: vec3f, d: vec3f, k: i32) -> vec3f {
	let w = look_of(k);
	let kind = (k % 5 + 5) % 5;
	let glow = pow(max(dot(d, normalize(w.sun)), 0.), 3.);
	if (hit.y >= 2.) {
		let petal = mix(mix(w.accent, vec3f(1., .80, .75), step(.45, hit.z)), vec3f(.30, .25, .95), step(.78, hit.z));
		return select(petal, vec3f(1., .62, .05), hit.y > 2.5) * (w.sunlight * .42 + w.high * .5 + w.low * .15) + select(0., .8, kind == 3) * w.accent;
	}
	let tip = mix(w.ground * vec3f(1.5, 1.35, .9), w.ground * vec3f(3., 2., 1.), hit.z);
	let c = mix(w.ground * .10, tip * (.65 + .7 * noise(p.xz * .9)), pow(hit.y, .8)) * (w.sunlight * (.42 + .9 * glow * hit.y) + mix(w.low, w.high, .4) * .35);
	return c + select(0., 1., kind == 3) * w.accent * pow(hit.y, 5.) * .55;
}
fn image(uv: vec2f) -> vec3f {
	let walk = u.time * .85 + GAP * .28;
	var k = i32(floor(walk / GAP));
	let sway = sin(walk * .24) * .22;
	let eye = vec3f(sway, 1.55 + sin(walk * 3.2) * .025, walk);
	let d = ray(uv, u.look.x, u.look.y - .01, 1.4);
	var start = .02;
	var light = vec3f(0.);
	// Follow the ray through at most four openings.
	for (var hop = 0; hop < 5; hop++) {
		let z = f32(k + 1) * GAP;
		let cross_ = select(1e4, (z - eye.z) / d.z, d.z > .001);
		let through = hop < 4 && cross_ < 90. && opening((eye + d * cross_).xy) < 0.;
		let stop = select(95., cross_, through);
		var t = start;
		var ground_hit = false;
		for (var i = 0; i < 130; i++) {
			let p = eye + d * t;
			let g = (p.y - land(p.xz, k)) * .5;
			let f = min(frame_distance(p, z), frame_distance(p, z - GAP));
			if (f < .0015 * t) {
				let tuft = blades(eye, d, min(t, 9.), k);
				if (tuft.x > start) { return light + meadow(tuft, eye + d * tuft.x, d, k); }
				return light + stone(p, select(z, z - GAP, abs(p.z - z) > 2.), select(k, k - 1, abs(p.z - z) > 2.));
			}
			if (g < .001 * t) { ground_hit = true; break; }
			t += max(min(g, f), .004 * t + .012 * max(t - 14., 0.));
			if (t > stop) { break; }
		}
		let tuft = blades(eye, d, min(min(t, stop), 9.), k);
		if (tuft.x > start) { return light + meadow(tuft, eye + d * tuft.x, d, k); }
		if (ground_hit) { return light + shade(eye + d * t, d, t, k); }
		if (!through && t < 95. && (eye + d * t).y < land((eye + d * t).xz, k) + .3 + .03 * t) { return light + shade(eye + d * t, d, t, k); } // skimming a hill
		if (!through) { return light + sky(d, k); }
		// A thin skin of light where the worlds touch.
		let at = eye + d * cross_;
		let o = -opening(at.xy);
		let film = fbm(at.xy * 2.2 + vec2f(u.time * .25, -u.time * .4), 4);
		light += look_of(k + 1).accent * (exp(-o * 9.) * .55 * (.5 + film) + smoothstep(.58, .75, film) * .07) * exp(-cross_ * .03);
		// Inside the opening's thickness the frame still belongs to both.
		start = cross_ + .001;
		k++;
	}
	return light + sky(d, k);
}

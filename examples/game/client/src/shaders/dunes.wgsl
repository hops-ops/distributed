// Wind-shaped sand: a long climb, a sharp crest, a steep drop. Single grains
// flash when they happen to face you. Heat bends the view near the ground.
const SUN = vec3f(-.70, .175, .69);

fn dune(p: vec2f) -> f32 {
	let q = p + (vec2f(noise(p * .012), noise(p * .012 + 7.)) - .5) * 60.;
	let s = noise(q * vec2f(.021, .013)) * 2. - 1.;
	let big = select(pow(1. + s, 1.7), exp(-3.4 * s), s > 0.);
	// Crests rise and dip along their length instead of ending as mesas.
	let tall = 3. + 19. * pow(noise(p * .019 + 40.), 1.6);
	let s2 = noise(q * vec2f(.080, .044) + 31.) * 2. - 1.;
	let small = select(1. + s2, exp(-3. * s2), s2 > 0.);
	return big * tall + small * (.35 + 1.1 * noise(p * .05)) * (1. - .7 * big) + noise(p * .006) * 6.;
}
// Someone is out here. They walk a winding line and leave prints.
fn trail(z: f32) -> f32 { return -4.3 + 1.5 * sin(z * .17 + .4) + .5 * sin(z * .43); }
const PACE = .58;
// Height they have left in the sand at `p`, below or above the rest of it, and
// how much their feet have scuffed the ripples away.
fn tread(p: vec2f, w: vec3f) -> vec2f {
	let pace = floor(p.y / PACE);
	let at = vec2f(trail((pace + .5) * PACE), (pace + .5) * PACE);
	if (at.y > w.z || at.y < 38.) { return vec2f(0.); }
	let way = normalize(vec2f(trail(at.y + .3) - at.x, .3));
	let key = vec2f(pace, 3.);
	let loose = (vec2f(noise(p * 34.), noise(p * 34. + 9.)) - .5) * .010;
	let o = p - at + loose;
	// x runs toward the outside of the foot, y toward the toes, which turn out.
	var q = vec2f((o.x * way.y - o.y * way.x) * (1. - 2. * abs(pace % 2.)) - .095, dot(o, way) + (hash(key) - .5) * .07);
	q.x -= q.y * (.10 + .18 * hash(key + 5.));
	let heel = smoothstep(.06, -.10, q.y);
	let arch = .016 * exp(-pow((q.y + .01) / .045, 2.)) * smoothstep(.02, -.04, q.x);
	let sole = length(vec2f(q.x, q.y - clamp(q.y, -.10, .085))) - mix(.066, .050, heel) + arch;
	// Wind fills old prints in and rounds them off.
	let fresh = exp((at.y - w.z) * .07);
	let soft = mix(.035, .012, fresh);
	let deep = (.034 + .020 * smoothstep(.0, .11, q.y) + .010 * heel) * mix(.30, 1., fresh);
	let rim = .013 * fresh * exp(-pow((sole - .032) / .020, 2.)) * (.35 + 1.3 * noise(p * 13. + 4.));
	// The toe drags a little on its way to the next step.
	let drag = .010 * fresh * exp(-pow(q.x / .020, 2.)) * smoothstep(.10, .15, q.y) * smoothstep(.27, .17, q.y);
	return vec2f(rim - drag - deep * smoothstep(soft, -.040, sole), smoothstep(.075, .02, sole) * mix(.4, 1., fresh));
}
fn wanderer() -> vec3f {
	let z = 61. + (u.time * .55) % 34.;
	return vec3f(trail(z), dune(vec2f(trail(z), z)), z);
}
fn cloak(q: vec3f) -> vec2f { // distance, and 1 on the scarf
	let stride = u.time * .55 * 3.1416 / PACE;
	let folds = .018 * sin(atan2(q.z, q.x) * 6. + q.y * 3.) * smoothstep(1.4, .2, q.y);
	let wind = q - vec3f(.10, 0., -.04) * (1.3 - q.y) * (1. + .2 * sin(stride));
	let robe = max(length(wind.xz) - .10 - .17 * smoothstep(1.5, .05, q.y) + folds, max(q.y - 1.42, .02 - q.y));
	let hood = length((q - vec3f(0., 1.50, 0.)) * vec3f(1., .82, 1.)) - .125;
	let s = clamp(q.x, 0., 1.15);
	let flutter = q - vec3f(s, 1.38 - .10 * s + .09 * sin(s * 6. - u.time * 7.) * s, .10 * sin(s * 4. - u.time * 5.) * s);
	let scarf = max(length(flutter.xy) - .016, abs(flutter.z) - .075 + .03 * s);
	return vec2f(min(min(robe, hood), scarf) * .7, step(scarf, min(robe, hood)));
}
fn trace(from_: vec3f, d: vec3f, far: f32, steps: i32) -> f32 {
	var t = .25;
	var before = 0.;
	for (var i = 0; i < steps; i++) {
		let p = from_ + d * t;
		let gap = p.y - dune(p.xz);
		if (gap < 0.) {
			var near = before;
			for (var k = 0; k < 6; k++) {
				let mid = (near + t) * .5;
				let m = from_ + d * mid;
				if (m.y < dune(m.xz)) { t = mid; } else { near = mid; }
			}
			return t;
		}
		before = t;
		t += max(gap * .6, .0024 * t);
		if (t > far || (p.y > 32. && d.y > 0.)) { return -1.; }
	}
	return t; // out of steps means skimming a crest
}
fn sunlit(p: vec3f) -> f32 {
	var shade = 1.;
	var t = .25;
	for (var i = 0; i < 36; i++) {
		let q = p + normalize(SUN) * t;
		let gap = q.y - dune(q.xz);
		shade = min(shade, .5 + 26. * gap / t);
		if (shade < 0. || q.y > 32.) { break; }
		t += clamp(gap * .9, .15 + t * .04, 9.);
	}
	// The wanderer's long shadow: how near the ray to the sun passes to them.
	let w = wanderer() - p;
	let l = normalize(SUN);
	let along = dot(w.xz, l.xz) / dot(l.xz, l.xz);
	let high = l.y * along - w.y;
	if (along > 0. && high < 1.65) { shade = min(shade, smoothstep(.0, .06 + along * .012, length(w.xz - l.xz * along) - (.10 + .15 * smoothstep(1.5, .1, high)) * sqrt(clamp((1.65 - high) * 7., 0., 1.))) + step(high, -.2)); }
	return smoothstep(0., 1., shade);
}
fn sky(d: vec3f) -> vec3f {
	let s = max(dot(d, normalize(SUN)), 0.);
	let up = clamp(d.y, 0., 1.);
	var c = mix(vec3f(.98, .55, .28), vec3f(.42, .42, .50), smoothstep(0., .20, up));
	c = mix(c, vec3f(.075, .19, .40), smoothstep(.10, .75, up));
	c += vec3f(1., .55, .22) * (pow(s, 5.) * .30 + pow(s, 40.) * .55) + vec3f(1., .86, .62) * smoothstep(.99978, .99986, s) * 20.;
	// High thin cloud, combed by the same wind.
	let q = d.xz / (up + .12);
	let streak = fbm(q * vec2f(.6, 2.4) + vec2f(u.time * .01, 0.) + fbm(q * 1.3, 3) * 1.2, 5);
	return c + mix(vec3f(.9, .55, .42), vec3f(1., .72, .45), s) * smoothstep(.48, .80, streak) * smoothstep(.02, .25, up) * .34;
}
fn image(uv: vec2f) -> vec3f {
	let at = vec2f(-5. + sin(u.time * .07) * 2.5, 50. + sin(u.time * .05) * 4.);
	let from_ = vec3f(at.x, dune(at) + 2.6, at.y);
	let low = smoothstep(.16, 0., abs(uv.y + .02 - u.look.y * 1.5));
	let shimmer = (noise(vec2f(uv.x * 26., uv.y * 60. - u.time * 5.)) - .5) * .0030 * low;
	let d = ray(uv + shimmer, u.look.x - .13, u.look.y - .05, 1.45);
	let l = normalize(SUN);
	var t = trace(from_, d, 420., 250);
	var c = sky(d);
	let w = wanderer();
	if (t > 0.) {
		var p = from_ + d * t;
		let e = .02 + t * .002;
		let h = dune(p.xz);
		let grade = vec2f(dune(p.xz + vec2f(e, 0.)) - h, dune(p.xz + vec2f(0., e)) - h) / e;
		// Footprints are hollows, so look into them: follow the ray on down past
		// the surface, then see whether the rim keeps the low sun out.
		var print = vec2f(0.);
		var dent = vec2f(0.);
		var open = 1.;
		let near = smoothstep(46., 22., t);
		if (near > 0. && abs(p.x - trail(p.z)) < .7 && p.z < w.z + .6) {
			let fall = max(dot(grade, d.xz) - d.y, .10);
			var s = -.03 / fall;
			for (var i = 0; i < 16; i++) {
				print = tread(p.xz + d.xz * s, w);
				if (-fall * s < print.x) { break; }
				s += .0062 / fall;
			}
			p += d * s;
			let k = .006 + t * .0006;
			dent = (vec2f(tread(p.xz + vec2f(k, 0.), w).x, tread(p.xz + vec2f(0., k), w).x) - print.x) / k * near;
			let rise = l.y - dot(grade, l.xz);
			for (var i = 1; i < 9; i++) {
				let s = f32(i) * .032;
				open = min(open, smoothstep(-.004, .005, print.x + rise * s - tread(p.xz + l.xz * s, w).x));
			}
			open = mix(1., open, near);
			print *= near;
		}
		// Ripples: crests wander, split and join, and die out on steep sand.
		let q = p.xz + (vec2f(noise(p.xz * .22), noise(p.xz * .22 + 8.)) - .5) * 1.7;
		let phase = q.x * 24. + noise(p.xz * vec2f(1.6, .9)) * 3.2;
		let ripple = (sin(phase) + .35 * sin(phase * 2. + 1.)) * .13 * smoothstep(30., 3., t) * smoothstep(1.1, .35, length(grade));
		let n = normalize(vec3f(-grade.x - ripple * (1. - print.y) - dent.x, 1., -grade.y - ripple * .3 * (1. - print.y) - dent.y));
		let lit = max(dot(n, l), 0.) * sunlit(p + vec3f(0., .05 - print.x, 0.)) * open;
		let grain = .86 + .28 * noise(p.xz * 70.) * smoothstep(16., 2., t);
		let sand = mix(vec3f(.72, .27, .095), vec3f(.80, .39, .175), fbm(p.xz * .05, 3)) * grain;
		let bounce = max(dot(n, normalize(vec3f(-l.x, .3, -l.z))), 0.);
		c = sand * (vec3f(1., .68, .38) * lit * 2.7 + vec3f(.17, .23, .46) * (.55 + .45 * n.y) * (1. + print.x * 7.) + vec3f(.16, .07, .035) * bounce);
		let cell = floor(p.xz * 170.);
		let facet = normalize(vec3f(hash(cell) - .5, .6, hash(cell + 7.) - .5));
		c += vec3f(1., .86, .6) * pow(max(dot(reflect(d, facet), l), 0.), 70.) * lit * 9. * smoothstep(9., 1.5, t);
		let far = 1. - exp(-pow(t * .0040, 1.5));
		c = mix(c, sky(normalize(vec3f(d.x, .025, d.z))) * .92, far);
	}
	let center = w + vec3f(.3, .85, 0.) - from_;
	let nearest = dot(center, d);
	if (nearest > 0. && length(center - d * nearest) < 1.3) {
		var s = max(nearest - 1.4, .1);
		for (var i = 0; i < 50; i++) {
			let h = cloak(from_ + d * s - w).x;
			if (h < .003 || s > nearest + 1.4) { break; }
			s += h;
		}
		if (s < nearest + 1.4 && (t < 0. || s < t)) {
			let q = from_ + d * s - w;
			let e = vec2f(.008, 0.);
			let n = normalize(vec3f(cloak(q + e.xyy).x, cloak(q + e.yxy).x, cloak(q + e.yyx).x) - cloak(q).x);
			let dye = mix(vec3f(.30, .030, .022), vec3f(.75, .30, .05), max(cloak(q).y, smoothstep(.03, .0, abs(q.y - .16)) * .7));
			let through = pow(max(dot(d, l), 0.), 3.) * (.25 + .75 * cloak(q).y);
			let far = 1. - exp(-pow(s * .0040, 1.5));
			c = mix(dye * (vec3f(1., .68, .38) * (max(dot(n, l), 0.) * 2.9 + through * 1.2) + vec3f(.20, .22, .36) * (.6 + .4 * n.y) + vec3f(.25, .12, .05) * max(-n.y + .3, 0.)), sky(normalize(vec3f(d.x, .025, d.z))) * .92, far);
			t = s;
		}
	}
	// Sand smoking off the crests.
	let reach = select(t, 140., t < 0.);
	var veil = 0.;
	for (var i = 1; i < 13; i++) {
		let s = f32(i * i) * .95;
		if (s > reach) { break; }
		let p = from_ + d * s;
		let over = p.y - dune(p.xz);
		let puff = fbm(vec2f(p.x * .16 - u.time * 1.1, p.z * .34 + p.y * .9), 4);
		veil += smoothstep(.45, .85, puff) * exp(-over * 1.1) * (.05 + .012 * f32(i));
	}
	return mix(c, vec3f(1., .62, .34) * 1.1, clamp(veil * .55, 0., .6));
}

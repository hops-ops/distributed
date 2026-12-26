// Sunbeams are the gaps in the canopy, followed through mist. Leaves glow
// because light passes through them, and bark is carved, not painted.
const SUN = vec3f(.30, .62, .72);
const CROWN = 9.;
const WATER = -.46;

// The tree in a cell: its axis at height `y`, and how thick it is there.
fn tree(id: vec2f, y: f32) -> vec3f {
	let at = (id + .5 + (vec2f(hash(id), hash(id + 31.)) - .5) * .5) * 5.;
	let lean = vec2f(hash(id + 3.) - .5, hash(id + 5.) - .5) * y * .10;
	return vec3f(at + lean, select(.32 + .5 * hash(id + 57.), 0., abs(at.x) < 1.6) * (1. - .045 * y));
}
// Limbs: they leave the trunk in tiers, rise, and fork twice. Folding space
// across a limb makes two of it, so each tier costs one distance.
fn limbs(p: vec3f) -> f32 {
	var d = 9.;
	let corner = round(p.xz / 5.);
	for (var i = 0; i < 4; i++) {
		let id = corner - vec2f(f32(i & 1), f32(i >> 1));
		let at = tree(id, p.y);
		if (at.z == 0.) { continue; }
		let q = p.xz - at.xy;
		let r = length(q);
		if (r > 4.) { d = min(d, r - 3.5); continue; }
		let round_ = atan2(q.y, q.x) / TAU * 4.;
		for (var tier = 0; tier < 3; tier++) {
			// How far off this whole tier must be, at the least.
			let off = abs(p.y - 4.05 - f32(tier) * 1.4 - r * .55 - .05 * r * r) - .75 - r * .32;
			if (off > .4) { d = min(d, off); continue; }
			let key = id + f32(tier) * 17.;
			let turns = round_ + hash(key + 2.);
			let limb = key + ((floor(turns) + 8.) % 4.) * 5.;
			let a = (fract(turns) - .5) * TAU / 4. + (hash(limb) - .5) * .6;
			let s = r * cos(a);
			var x = r * sin(a) + .16 * sin(s * 2.3 + hash(limb + 1.) * TAU) * min(s, 1.);
			var y = p.y - 3.5 - f32(tier) * 1.4 - 1.1 * hash(limb + 2.) - s * (.35 + .40 * hash(limb + 3.)) - .05 * s * s;
			let one = max(s - .9, 0.);
			y -= sign(x) * one * .20;
			x = abs(x) - one * .42;
			let two = max(s - 1.9, 0.);
			y += sign(x) * two * .25;
			x = abs(x) - two * .40;
			d = min(d, max(length(vec2f(x, y * .85)) - at.z * .36 * pow(max(1. - s / 3.7, 0.), 1.3) - .010, s - 3.5));
		}
	}
	return d;
}
fn trunk(p: vec3f) -> vec2f { // distance, and depth of the bark's grooves
	let id = floor(p.xz / 5.);
	let at = tree(id, p.y);
	if (at.z == 0.) { return crown(p, vec2f(1.5, 0.)); }
	let r = at.z;
	let q = p.xz - at.xy;
	let a = atan2(q.y, q.x);
	let roots = exp(-max(p.y, 0.) * 1.5) * (.75 + .45 * sin(a * 5. + hash(id) * TAU));
	var d = length(q) - r * (1. + roots);
	var groove = 0.;
	if (d < .35) {
		groove = abs(noise(vec2f(a * 7. + noise(p.yy * 1.1) * 1.4, p.y * .9 + hash(id) * 50.)) - .5) * 2.;
		groove = mix(groove, noise(vec2f(a * 19., p.y * 3.4)), .3);
		groove = mix(groove, noise(vec2f(a * 47., p.y * 9.)), .22);
		d -= (groove - .5) * .13 * r;
	}
	return crown(p, vec2f(d, groove));
}
fn crown(p: vec3f, bark: vec2f) -> vec2f {
	if (p.y < 3.1) { return vec2f(min(bark.x, 3.4 - p.y), bark.y); }
	let limb = limbs(p);
	let blend = clamp(.5 + (bark.x - limb) * 2.5, 0., 1.);
	let d = mix(bark.x, limb, blend) - .2 * blend * (1. - blend);
	return vec2f(d, mix(bark.y, .25 + .6 * noise3(p * vec3f(17., 9., 17.)), blend));
}
fn brook(z: f32) -> f32 { return 1.25 * sin(z * .23 + .3) + .35 * sin(z * .61); }
fn ground(p: vec2f) -> f32 {
	let bed = (p.x - brook(p.y)) / (.62 + .30 * noise(vec2f(p.y * .5, 3.)));
	return mix(max(fbm(p * .22, 3) * 1.3 - .75, -.42) + noise(p * 2.7) * .07, -.72 + noise(p * 1.9) * .10, exp(-bed * bed));
}
fn gaps(p: vec3f) -> f32 {
	let q = p.xz + SUN.xz * (CROWN - p.y) / SUN.y;
	let sway = vec2f(sin(u.time * .4 + q.y * .3), cos(u.time * .33 + q.x * .3)) * .10;
	return smoothstep(.50, .66, noise(q * .62 + sway) * .56 + noise(q * 1.7 - sway) * .30 + noise(q * 4.6 + sway * 2.) * .14);
}
fn scene_normal(p: vec3f, bark: bool) -> vec3f {
	let e = vec2f(.012, 0.);
	if (bark) {
		let h = trunk(p).x;
		return normalize(vec3f(trunk(p + e.xyy).x, trunk(p + e.yxy).x, trunk(p + e.yyx).x) - h);
	}
	let h = ground(p.xz);
	return normalize(vec3f(h - ground(p.xz + e.xy * 4.), e.x * 4., h - ground(p.xz + e.yx * 4.)));
}
// Ferns as cutouts on planes across the view, nearest first; `flip` stands
// them along x instead. Returns distance (or -1), height up the frond, shade.
fn fern_rows(eye_: vec3f, d_: vec3f, reach: f32, flip: bool) -> vec3f {
	let eye = select(eye_, eye_.zyx, flip);
	let d = select(d_, d_.zyx, flip);
	if (abs(d.z) < .25) { return vec3f(-1.); }
	let way = sign(d.z);
	let first = round(eye.z / 1.2);
	for (var i = 0; i < 13; i++) {
		let row = first + f32(i) * way;
		let t = (row * 1.2 - eye.z) / d.z;
		if (t > reach) { break; }
		if (t < .4) { continue; }
		let p = eye + d * t;
		let cell = floor(p.x / 1.5 + .5 * abs(row % 2.));
		let key = vec2f(cell, row + select(0., 91., flip));
		let x = (cell + .5 - .5 * abs(row % 2.)) * 1.5 + (hash(key) - .5) * .5;
		let root = select(vec2f(x, row * 1.2), vec2f(row * 1.2, x), flip);
		if (hash(key + 5.) < .34 || abs(root.x) < .8) { continue; }
		let base = ground(root);
		if (base < WATER + .06) { continue; }
		let size = .50 + .45 * hash(key + 9.);
		let q = vec2f(p.x - x, p.y - base + .04);
		let r = length(q) / size;
		if (r > 1.15 || q.y < -.1) { continue; }
		let angle = atan2(q.x, q.y) + sin(u.time * .8 + x * 2.) * .05 * r;
		for (var k = 0; k < 9; k++) {
			let lean = (f32(k) - 4.) * .30 + (hash(key + f32(k)) - .5) * .22;
			let s = r * (1. + .12 * hash(key + f32(k) * 3.));
			let off = (angle - lean * (.55 + .85 * s)) * r * size;
			let leaflet = abs(fract(s * 17.) * 2. - 1.);
			let wide = .20 * size * pow(sin(min(s, 1.) * 3.1), .8) * (1. - .45 * s) * (.30 + .70 * leaflet) + .006;
			if (s < 1. && abs(off) < wide) { return vec3f(t, s, (.45 + .55 * hash(key + f32(k) * 7.)) * (.55 + .45 * smoothstep(0., .012, abs(off)))); }
		}
	}
	return vec3f(-1.);
}
fn ferns(eye: vec3f, d: vec3f, reach: f32) -> vec3f {
	let a = fern_rows(eye, d, reach, false);
	let b = fern_rows(eye, d, select(reach, a.x, a.x > 0.), true);
	return select(a, b, b.x > 0.);
}
// One flat spray of a crown, from below: twigs that start at the nearest trunk
// and keep forking, with leaves in pairs along them. Returns light through it,
// how much it covers, and 1 where it is wood.
fn spray(p: vec2f, y: f32, k: f32, soft: f32) -> vec3f {
	var to = vec2f(0.);
	var reach = 9.;
	var next = 9.;
	var key = vec2f(0.);
	let corner = round(p / 5.);
	for (var i = 0; i < 4; i++) {
		let id = corner - vec2f(f32(i & 1), f32(i >> 1));
		let at = tree(id, y);
		let far = select(9., length(p - at.xy), at.z > 0.);
		if (far < reach) { next = reach; reach = far; to = p - at.xy; key = id + k * 7.; } else { next = min(next, far); }
	}
	// Neighboring crowns leave each other a little room.
	let clump = noise(p * .42 + k * 5.1) * .6 + noise(p * 1.15 + k * 3.) * .4 - .35 * smoothstep(.45, 0., next - reach) - .3 * smoothstep(3.6, 4.8, reach);
	let turns = atan2(to.y, to.x) / TAU * 6. + hash(key) + (noise(p * .7 + k * 9.) - .5) * .50 + (noise(p * 2.6 + k * 3.) - .5) * .13 / (1. + reach);
	var side = ((floor(turns) + 12.) % 6.) * 2. + step(.5, fract(turns));
	var x = abs(fract(turns) - .5);
	for (var i = 0; i < 3; i++) {
		let start = .55 * exp2(f32(i) * 1.1);
		let apart = .25 * exp2(-f32(i)) * smoothstep(start, start * 1.7, reach);
		side = side * 2. + step(apart, x);
		x = abs(x - apart);
	}
	x *= TAU / 6. * reach;
	let s = reach / .15 + hash(vec2f(side, 1.));
	let id = vec2f(side, floor(s)) + key * 3.1;
	let lean = .95 + .7 * (hash(id) - .5) + sin(u.time * 1.1 + hash(id + 2.) * 9.) * .12;
	let q = vec2f((fract(s) - .5) * .15 + .065, x - .008);
	let l = vec2f(q.x * cos(lean) + q.y * sin(lean), q.y * cos(lean) - q.x * sin(lean)) / (.19 + .10 * hash(id + 4.));
	let blade = abs(l.y) - .25 * sin(pow(clamp(l.x, 0., 1.), .8) * 3.1416);
	let on = smoothstep(soft * 4., -soft * 4., blade) * step(0., l.x) * step(l.x, 1.) * step(.40, clump + (hash(id + 8.) - .5) * .30);
	let vein = 1. - .35 * smoothstep(.035, 0., abs(l.y)) - .14 * smoothstep(.3, .9, abs(sin((abs(l.y) * 1.2 - l.x) * 22.)));
	let wood = smoothstep(soft, -soft, x - mix(.034, .005, smoothstep(0., 3.2, reach))) * step(.30, clump);
	return vec3f((.40 + .60 * hash(id + 6.)) * vein, max(on, wood), wood);
}
// The canopy is eight sprays, one above the other. `leaf_out` works them out
// for a ray, nearest first, and returns where it can see no farther; `leaves`
// then lays the ones in front of `reach` over whatever the ray hit.
var<private> canopy: array<vec4f, 8>;
fn storey(k: i32, eye: vec3f, d: vec3f) -> f32 { return (5. + f32(k) * .60 - eye.y) / max(d.y, .001); }
fn leaf_out(eye: vec3f, d: vec3f) -> f32 {
	let toward = max(dot(d, normalize(SUN)), 0.);
	for (var i = 0; i < 8; i++) {
		let k = f32(i);
		let t = storey(i, eye, d);
		if (t > 60.) { return 60.; }
		let world = (eye + d * t).xz;
		let clump = noise(world * .42 + k * 5.1) * .6 + noise(world * 1.15 + k * 3.) * .4;
		let blur = smoothstep(12., 28., t);
		var leaf = vec3f(0.);
		if (blur < 1.) { leaf = spray(world, 5. + k * .60, k, .002 + .0012 * t); }
		let cover = mix(leaf.y, smoothstep(.38, .58, clump) * .8, blur);
		let shade = mix(leaf.x, .30 + .5 * smoothstep(.40, .7, clump), blur);
		// Sun through a leaf is yellow-green; a leaf over other leaves is dark.
		let through = shade * (.16 + .84 * pow(toward, 2.5)) * (.35 + k * .11);
		let glow = mix(mix(vec3f(.010, .034, .010), vec3f(.50, .74, .05), through), vec3f(.030, .024, .014), leaf.z * (1. - blur));
		canopy[i] = vec4f(mix(glow, vec3f(.24, .32, .13), smoothstep(10., 60., t) * .7), cover);
		if (cover > .98) { return t; }
	}
	return 60.;
}
fn leaves(eye: vec3f, d: vec3f, reach: f32, behind: vec3f) -> vec3f {
	var c = vec3f(0.);
	var seen = 1.;
	for (var i = 0; i < 8 && storey(i, eye, d) <= reach; i++) {
		c += seen * canopy[i].a * canopy[i].rgb;
		seen *= 1. - canopy[i].a;
	}
	return c + behind * seen;
}
// Color, and distance to whatever was hit.
fn world(eye: vec3f, d: vec3f, steps: i32) -> vec4f {
	let sun = normalize(SUN);
	let toward = max(dot(d, sun), 0.);
	let mist = mix(vec3f(.075, .150, .130), vec3f(.95, .74, .34), pow(toward, 6.) * .85);
	var t = .1;
	var kind = 0;
	var end = 60.;
	if (d.y > .02) { end = leaf_out(eye, d); }
	for (var i = 0; i < steps; i++) {
		let p = eye + d * t;
		let g = (p.y - ground(p.xz)) * .7;
		let b = trunk(p).x;
		if (min(g, b) < .003 * t) { kind = select(2, 1, g < b); break; }
		t += min(min(g, b * .85), 1.6);
		if (t > end || p.y > 11.) { t = end; break; }
	}
	var c = mist;
	if (kind > 0) {
		let p = eye + d * t;
		let n = scene_normal(p, kind == 2);
		var albedo = vec3f(0.);
		if (kind == 1) {
			// Fallen leaves: a few overlapping layers, each its own color and tilt.
			var litter = fbm(p.xz * 5., 4) * .5;
			for (var k = 0; k < 3; k++) {
				let q = turn(f32(k) * 1.1) * p.xz * (6. + f32(k) * 1.7) + f32(k) * 9.;
				let id = floor(q);
				let l = turn(hash(id) * TAU) * (fract(q) - .5 - (vec2f(hash(id + 2.), hash(id + 4.)) - .5) * .3);
				let on = smoothstep(.02, -.02, abs(l.y) - .20 * (1. - l.x * l.x * 6.)) * step(.35, hash(id + 6.));
				litter = mix(litter, (.35 + .75 * hash(id + 8.)) * (1. - .3 * smoothstep(.03, 0., abs(l.y))), on * smoothstep(14., 5., t));
			}
			let moss = smoothstep(.36, .60, fbm(p.xz * .8 + 4., 3));
			albedo = mix(mix(vec3f(.040, .022, .012), vec3f(.36, .17, .055), litter), mix(vec3f(.022, .060, .012), vec3f(.17, .32, .040), litter), moss);
		} else {
			let groove = trunk(p).y;
			let moss = smoothstep(.45, .75, fbm(p.xz * 2. + p.y * .6, 3) + .35 * exp(-p.y * .7) + .22 * max(n.y, 0.) - n.z * .15);
			albedo = mix(mix(vec3f(.035, .022, .014), vec3f(.26, .17, .11), groove), vec3f(.13, .24, .04) * (.5 + groove), moss);
		}
		let direct = gaps(p + n * .05) * max(dot(n, sun), 0.);
		c = albedo * (vec3f(1., .78, .42) * direct * 5.6 + vec3f(.10, .17, .13) * (.55 + .45 * n.y) + vec3f(.07, .11, .13) * max(-n.z, 0.));
		c = mix(mist, c, exp(-t * .024));
	}
	if (d.y > .02) { c = leaves(eye, d, t, c); }
	let fern = ferns(eye, d, min(t, 15.));
	if (fern.x > 0.) {
		t = fern.x;
		let p = eye + d * t;
		let light = gaps(p) * (.35 + 1.3 * pow(toward, 2.));
		let green = mix(vec3f(.010, .030, .010), mix(vec3f(.11, .22, .030), vec3f(.20, .24, .030), noise(p.xz * .7)), fern.y) * fern.z;
		c = mix(mist, green * (vec3f(1., .86, .42) * light * 5. + vec3f(.42, .62, .50)), exp(-t * .024));
	}
	return vec4f(c, t);
}
fn image(uv: vec2f) -> vec3f {
	let walk = u.time * .45 + 4.;
	let eye = vec3f(sin(walk * .21) * .5, fbm(vec2f(0., walk * .22), 2) * .5 + .95, walk);
	let d = ray(uv, u.look.x + .06, u.look.y + .06, 1.25);
	let toward = max(dot(d, normalize(SUN)), 0.);
	let seen = world(eye, d, 130);
	var c = seen.rgb;
	var t = seen.a;
	let pond = select(1e3, (WATER - eye.y) / d.y, d.y < 0.);
	if (pond < t) {
		// The brook: the canopy, upside down, over a bed of leaves.
		let p = eye + d * pond;
		let flow = p.xz * vec2f(4.2, 2.1) - vec2f(brook(p.z) * 4., u.time * .9);
		let wind = (vec2f(noise(flow), noise(flow + 7.)) - .5) * .085;
		let r = normalize(vec3f(d.x + wind.x, -d.y, d.z + wind.y));
		let fresnel = .24 + .76 * pow(1. + d.y, 3.5);
		let depth = t - pond;
		let mud = c * exp(-depth * vec3f(5.5, 4., 6.5)) * .55 + vec3f(.006, .015, .010);
		// Sun on the ripples, and threads of current catching the light.
		let sunny = gaps(p) * smoothstep(18., 5., pond);
		let thread = pow(1. - abs(noise(flow * 1.7 + 3.) * 2. - 1.), 9.);
		let glint = pow(max(dot(normalize(r + vec3f(wind.y, 0., wind.x) * 3.), normalize(SUN)), 0.), 240.) * 1.6 + thread * .22;
		// Leaves float where the wind has pushed them together.
		let q = turn(.6) * p.xz * 7.;
		let l = turn(hash(floor(q)) * TAU) * (fract(q) - .5);
		let raft = smoothstep(.02, -.02, abs(l.y) - .19 * (1. - l.x * l.x * 6.)) * step(.80, hash(floor(q) + 3.) + .5 * noise(p.xz * 1.1) - .27);
		c = mix(mix(mud, world(p + vec3f(0., .02, 0.), r, 60).rgb, fresnel) + vec3f(1., .88, .58) * glint * (.08 + sunny), mix(vec3f(.28, .13, .03), vec3f(.36, .30, .05), hash(floor(q) + 5.)) * (.25 + 2.4 * gaps(p)), raft * smoothstep(16., 6., pond));
		t = pond;
	}
	var shafts = 0.;
	let jitter = hash(uv * 733.);
	for (var i = 0; i < 34; i++) {
		let s = (f32(i) + jitter) * .78;
		if (s > t) { break; }
		let p = eye + d * s;
		shafts += gaps(p) * exp(-s * .055) * smoothstep(8.6, 6., p.y) * (.6 + .5 * noise3(p * .6 + vec3f(u.time * .1, 0., 0.)));
	}
	// Pollen and small flies, lit only inside the beams.
	for (var i = 0; i < 18; i++) {
		let k = f32(i);
		let at = eye + vec3f((hash(vec2f(k, 1.)) - .5) * 5., hash(vec2f(k, 2.)) * 2.4 - 1. + sin(u.time * .5 + k) * .2, 1.6 + hash(vec2f(k, 3.)) * 6. + cos(u.time * .4 + k * 2.) * .4);
		let to = at - eye;
		let along = dot(to, d);
		let gap = length(to - d * along);
		if (along < t) { c += vec3f(1., .85, .45) * gaps(at) * smoothstep(.014, .002, gap) * 1.6; }
	}
	return c + vec3f(1., .80, .42) * shafts * .024 * (.25 + 2.1 * pow(toward, 4.));
}

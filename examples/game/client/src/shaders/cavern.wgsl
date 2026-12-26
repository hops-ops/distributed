// Light enters a crystal, crosses it, and leaves at a slightly different angle
// for red, green and blue. That split is the rainbow along the edges.
const SHAFT = vec3f(.55, 0., 3.4);
const POOL = -1.70;
const GEMS = 6;
const FUNGI = 15;

fn flowstone(p: vec2f) -> f32 { return -1.92 + noise(p * .7) * .37 + noise(p * 2.3) * .10; }
fn floor_height(p: vec2f) -> f32 { // flowstone with loose stones lying on it
	let c = cells(p * 2.7);
	let wide = .14 + .16 * c.z;
	let stones = max(1. - c.x * c.x / (wide * wide), 0.) * wide * .26 * step(.45, c.z);
	return flowstone(p) + stones;
}
fn hanging(p: vec3f) -> f32 {
	let cell = floor(p.xz / 1.15);
	let id = hash(cell + 3.);
	let at = (cell + .3 + .4 * vec2f(hash(cell + 11.), hash(cell + 19.))) * 1.15;
	let r = length(p.xz - at);
	let tip = 2.7 - id * id * 1.9 + 1.4 * exp(-dot(at - SHAFT.xz, at - SHAFT.xz) * .5);
	let up = max(p.y - tip, 0.);
	return max(r - up * (.10 + .10 * id) * (1. + .035 * sin(p.y * 21. + id * 9.) + .10 * sin(p.y * 5. + id * 20.)), (tip - p.y) * .7) * .82;
}
fn rock(p: vec3f) -> f32 {
	let wall = (1. - length((p - vec3f(0., 0., 2.)) / vec3f(6.8, 4.3, 8.5))) * 4.3;
	// Skip each kind of detail until it can matter.
	var ground = p.y + 1.35;
	if (ground < .25) { ground = p.y - floor_height(p.xz); }
	var teeth = p.y * -.8 + .8;
	if (teeth < .3) { teeth = hanging(p); }
	let base = min(min(wall - .7, ground), max(teeth, wall - 2.6));
	if (wall > 2.4) { return base; }
	let rough = noise3(p * vec3f(.8, .55, .8)) * 1.1 + noise3(p * vec3f(2.3, 1.2, 2.3)) * .45 + (1. - abs(noise3(p * 4.3) * 2. - 1.)) * .16;
	return min(min(wall - .7 + rough, ground), max(teeth, wall - 2.6));
}
fn cluster(k: i32) -> vec4f { // base, size
	switch k {
		case 0: { return vec4f(-2.5, -1.8, 1.7, 1.); }
		case 1: { return vec4f(2.7, -1.8, 2.1, .92); }
		case 2: { return vec4f(.35, -1.8, 5.0, 1.65); }
		case 3: { return vec4f(-1.75, -1.85, -1.1, .42); }
		case 4: { return vec4f(4.2, -1.7, 5.2, 1.1); }
		default: { return vec4f(1.95, -1.95, -1.55, .36); }
	}
}
fn tint(p: vec3f) -> vec3f {
	if (p.z > 3.4 && p.x < 2.5) { return vec3f(.95, .34, .86); }
	return select(vec3f(1., .52, .20), vec3f(.20, .80, .97), p.x < 0.);
}
fn gems(p: vec3f) -> f32 {
	var best = 1e3;
	for (var k = 0; k < GEMS; k++) {
		let c = cluster(k);
		let local = (p - c.xyz) / c.w;
		let reach = length(local - vec3f(0., 1., 0.)) - 2.;
		if (reach > .4 || reach * c.w > best) { best = min(best, max(reach, .4) * c.w); continue; }
		for (var j = 0; j < 7; j++) {
			let seed = vec2f(f32(k) * 7. + 1., f32(j) * 3. + 2.);
			let around = f32(j) * .92 + hash(seed) * .6;
			let lean = select(.32 + hash(seed + 4.) * .42, .06, j == 0);
			var q = local;
			let flat_ = turn(around) * q.xz;
			let tip = turn(lean) * vec2f(flat_.x, q.y);
			q = vec3f(tip.x, tip.y, flat_.y);
			let tall = select(.75 + hash(seed + 8.) * 1.0, 2.35, j == 0);
			let r = select(.15 + hash(seed + 12.) * .13, .36, j == 0);
			let a = abs(q.xz);
			let side = max(a.x * .866 + a.y * .5, a.y);
			best = min(best, max(max(side - r, side * .87 + (q.y - tall) * .5), -q.y - .5) * c.w);
		}
	}
	return best;
}
// Worked out once per pixel by `plant`: base of each mushroom, and its size.
var<private> mushrooms: array<vec4f, FUNGI>;
fn plant() { for (var j = 0; j < FUNGI; j++) { mushrooms[j] = mushroom(j); } }
fn mushroom(j: i32) -> vec4f { // they grow in three rings, around these spots
	let k = f32(j);
	let g = f32(j % 3);
	let home = vec2f(-1.15 + g * 1.45 + step(1.5, g) * .35, -.55 + .9 * hash(vec2f(g, 41.)) + .5 * step(.5, g));
	let p = home + (vec2f(hash(vec2f(k, 3.)), hash(vec2f(k, 5.))) - .5) * vec2f(1.5, 1.7);
	return vec4f(p.x, max(flowstone(p), POOL - .05), p.y, .075 + .15 * pow(hash(vec2f(k, 7.)), 2.));
}
fn fungi(p: vec3f) -> vec2f { // distance, height on the cap
	var best = vec2f(1e3, 0.);
	let above = p.y + .75;
	if (above > .2) { return vec2f(above, 0.); }
	for (var j = 0; j < FUNGI; j++) {
		let m = mushrooms[j];
		var q = (p - m.xyz) / m.w;
		let far = length(q - vec3f(0., 2., 0.)) - 3.2;
		if (far > .6) { if (far * m.w < best.x) { best = vec2f(far * m.w, 0.); } continue; }
		let lean = (hash(vec2f(f32(j), 13.)) - .5) * .5;
		q.x -= lean * q.y * q.y * .2;
		let stem = max(length(q.xz) - .13 - .10 * exp(-q.y * 2.2), abs(q.y - 1.3) - 1.6);
		// A bell: thin shell, rim turned down.
		let c = q - vec3f(0., 2.55, 0.);
		let r = length(c.xz);
		let shell = abs(length(vec3f(c.x, c.y * 1.35 + r * r * .30, c.z)) - 1.) - .045;
		let cap = max(shell * .62, -(c.y + .34));
		let d = min(stem, cap) * m.w;
		if (d < best.x) { best = vec2f(d, select(0., 1. + clamp(c.y + .4, 0., 1.), cap < stem)); }
	}
	return best;
}
fn glow_color(k: f32) -> vec3f { return mix(vec3f(.05, .85, .60), vec3f(.20, .34, 1.), hash(vec2f(k, 9.))); }
fn fungus_light(p: vec3f, n: vec3f) -> vec3f {
	var sum = vec3f(0.);
	for (var j = 0; j < FUNGI; j++) {
		let m = mushrooms[j];
		let to = m.xyz + vec3f(0., m.w * 2.2, 0.) - p;
		let pulse = .8 + .2 * sin(u.time * .9 + f32(j) * 2.);
		sum += glow_color(f32(j % 3)) * pulse * m.w * (.30 + .70 * max(dot(n, normalize(to)), 0.)) / (.05 + dot(to, to));
	}
	return sum * .85;
}
fn beam(p: vec3f) -> f32 {
	let axis = SHAFT.xz + vec2f(.22, -.10) * p.y;
	let d = length(p.xz - axis) / (.55 - p.y * .06);
	return exp(-d * d * 2.4) * smoothstep(-1.75, -1.6, p.y);
}
// What a ray sees from inside a crystal: cheap, and only seen distorted.
fn surroundings(p: vec3f, d: vec3f) -> vec3f {
	let up = pow(max(dot(d, normalize(vec3f(SHAFT.x, 4., SHAFT.z) - p)), 0.), 7.);
	let facets = noise3(d * 5. + p);
	return vec3f(.55, .78, 1.) * up * 6. + mix(vec3f(.02, .025, .05), vec3f(.05, .26, .24), smoothstep(.2, -.6, d.y)) * (.4 + facets * 1.5) + vec3f(.9, .95, 1.) * pow(facets, 9.) * 5.;
}
fn gem_normal(p: vec3f) -> vec3f {
	let e = vec2f(1., -1.) * .005;
	return normalize(e.xyy * gems(p + e.xyy) + e.yyx * gems(p + e.yyx) + e.yxy * gems(p + e.yxy) + e.xxx * gems(p + e.xxx));
}
fn rock_normal(p: vec3f) -> vec3f {
	let e = vec2f(1., -1.) * .012;
	return normalize(e.xyy * rock(p + e.xyy) + e.yyx * rock(p + e.yyx) + e.yxy * rock(p + e.yxy) + e.xxx * rock(p + e.xxx));
}
fn crystal(p: vec3f, d: vec3f) -> vec3f {
	let n = gem_normal(p);
	let inside = refract(d, n, 1. / 1.5);
	var t = .03;
	for (var i = 0; i < 34; i++) {
		let h = -gems(p + inside * t);
		if (h < .001) { break; }
		t += max(h, .006);
	}
	let out_ = p + inside * t;
	let back = -gem_normal(out_);
	var c = vec3f(0.);
	for (var k = 0; k < 3; k++) {
		var bent = refract(inside, back, 1.42 + f32(k) * .075);
		if (dot(bent, bent) < .01) { bent = reflect(inside, back); }
		c[k] = surroundings(out_, bent)[k];
	}
	let hue = tint(p);
	let glass = c * exp(-(1.05 - hue) * t * 1.5) * 1.7 + hue * (.05 + .22 * exp(-(p.y + 1.8) * 1.5));
	// Capped: a sliver of edge would otherwise sparkle white.
	let fresnel = .04 + .96 * pow(1. - max(dot(-d, n), .22), 5.);
	return mix(glass, surroundings(p, reflect(d, n)) * 1.3, fresnel) + hue * beam(p) * .8;
}
struct Hit { t: f32, kind: i32, cap: f32 }
fn trace(from_: vec3f, d: vec3f, steps: i32) -> Hit {
	var t = .03;
	for (var i = 0; i < steps; i++) {
		let p = from_ + d * t;
		let g = gems(p);
		let f = fungi(p);
		let r = rock(p) * .60;
		let h = min(r, min(g, f.x));
		if (h < .0010 * t + .0002) { return Hit(t, select(select(3, 2, g < f.x), 1, r < min(g, f.x)), f.y); }
		t += h * .92;
		if (t > 18.) { break; }
	}
	return Hit(18., 0, 0.);
}
fn surface(p: vec3f, d: vec3f, hit: Hit) -> vec3f {
	if (hit.kind == 2) { return crystal(p, d); }
	if (hit.kind == 3) {
		let e = vec2f(.0025, 0.);
		let h = fungi(p).x;
		let n = normalize(vec3f(fungi(p + e.xyy).x, fungi(p + e.yxy).x, fungi(p + e.yyx).x) - h);
		var hue = vec3f(0.);
		var best = 9.;
		for (var j = 0; j < FUNGI; j++) {
			let m = mushrooms[j];
			let far = length(p - m.xyz - vec3f(0., m.w * 2., 0.)) / m.w;
			if (far < best) { best = far; hue = glow_color(f32(j % 3)); }
		}
		let edge = pow(1. - max(dot(-d, n), 0.), 2.);
		// Light gathers in the rim and the gills; the crown stays skin-colored.
		let rim = select(.16, .10 + 1.5 * pow(clamp(2. - hit.cap, 0., 1.), 2.2) + .9 * max(-n.y, 0.), hit.cap > .5);
		let skin = mix(vec3f(.30, .24, .34), hue, .35) * (.4 + .6 * n.y) * .16;
		return skin + hue * (rim * 1.25 + edge * .42) * (.55 + .75 * noise3(p * 44.)) * (.85 + .15 * sin(u.time * .9)) + vec3f(.8, .95, 1.) * pow(max(dot(reflect(d, n), normalize(vec3f(.2, 1., .3))), 0.), 40.) * .3;
	}
	if (hit.kind == 0) { return vec3f(.003, .006, .012); }
	let grit = vec3f(noise3(p * 17.), noise3(p * 17. + 5.), noise3(p * 17. + 11.)) + .5 * vec3f(noise3(p * 41.), noise3(p * 41. + 5.), noise3(p * 41. + 11.)) - .75;
	let n = normalize(rock_normal(p) + grit * .42);
	var near_gem = vec3f(0.);
	for (var k = 0; k < GEMS; k++) {
		let c = cluster(k);
		let to = c.xyz + vec3f(0., .9 * c.w, 0.) - p;
		near_gem += tint(c.xyz) * c.w * (.25 + .75 * max(dot(n, normalize(to)), 0.)) / (.5 + dot(to, to)) * .95;
	}
	let stone = mix(vec3f(.075, .068, .088), vec3f(.26, .22, .22), fbm3(p * vec3f(2.4, 4.5, 2.4), 4));
	let from_shaft = normalize(vec3f(SHAFT.x, -.8, SHAFT.z) - p);
	let lamp = fungus_light(p, n) + near_gem;
	var c = stone * (lamp * 1.25 + vec3f(.7, .88, 1.) * (beam(p) * max(n.y, 0.) * 7. + .20 * max(dot(n, from_shaft), 0.) / (1. + .10 * dot(p - SHAFT, p - SHAFT))) + vec3f(.020, .030, .058));
	c += lamp * pow(1. - max(dot(-d, n), 0.), 4.) * .30;
	// Seams of the same crystal run through the rock.
	let seam = pow(1. - abs(noise3(p * vec3f(.75, 1.05, .75) + noise3(p * 2.6) * .35 + 3.) * 2. - 1.), 46.) * smoothstep(.42, .66, noise3(p * .8 + 20.)) * smoothstep(.75, .35, n.y);
	c += tint(p) * seam * (.35 + .9 * noise3(p * 13.)) * (.75 + .25 * sin(u.time * .7 + p.x));
	// Mica.
	let cell = floor(p * 26.);
	return c + tint(p) * step(.985, hash3(cell)) * pow(max(dot(normalize(vec3f(hash3(cell + 1.), hash3(cell + 2.), hash3(cell + 3.)) - .5), -d), 0.), 7.) * .8;
}
fn dust(from_: vec3f, d: vec3f, reach: f32, jitter: f32) -> vec3f {
	var sum = 0.;
	for (var i = 0; i < 26; i++) {
		let s = (f32(i) + jitter) * .42;
		if (s > reach) { break; }
		let q = from_ + d * s;
		sum += beam(q) * (.35 + noise3(q * 3. - vec3f(0., u.time * .12, 0.)));
	}
	return vec3f(.55, .78, 1.) * sum * .13;
}
fn image(uv: vec2f) -> vec3f {
	let eye = vec3f(sin(u.time * .13) * .7, -.62 + sin(u.time * .17) * .10, -3.6);
	let d = ray(uv, u.look.x - sin(u.time * .13) * .10, u.look.y + .06, 1.2);
	plant();
	let hit = trace(eye, d, 130);
	let pool = select(1e3, (POOL - eye.y) / d.y, d.y < 0.);
	let jitter = hash(uv * 811.);
	if (pool > hit.t) { return surface(eye + d * hit.t, d, hit) + dust(eye, d, hit.t, jitter); }
	// Still water: the bed shows through, the cave is mirrored in it.
	let p = eye + d * pool;
	let ripple = (vec2f(noise(p.xz * 5. + u.time * .4), noise(p.xz * 5. - u.time * .3 + 7.)) - .5) * .020;
	let ring = p.xz - vec2f(-.3, .9);
	let age = fract(u.time * .22) * 3.4;
	let wave = sin((length(ring) - age) * 26.) * exp(-pow((length(ring) - age) * 4., 2.)) * exp(-age * 1.1) * .10;
	let n = normalize(vec3f(ripple.x + wave * ring.x, 1., ripple.y + wave * ring.y));
	let r = normalize(reflect(d, n));
	let up = vec3f(r.x, max(r.y, .002), r.z);
	let seen = trace(p + vec3f(0., .01, 0.), up, 70);
	let fresnel = .06 + .94 * pow(1. - max(dot(-d, n), 0.), 4.);
	let bed = surface(eye + d * hit.t, d, hit) * exp(-(hit.t - pool) * vec3f(3.2, 1.5, 1.2)) * .7 + vec3f(.0, .010, .014);
	return mix(bed, surface(p + up * seen.t, up, seen), fresnel) + dust(eye, d, pool, jitter);
}

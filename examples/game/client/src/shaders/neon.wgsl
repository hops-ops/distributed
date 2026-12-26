// Wet ground is a second trip through the same city, bent by puddles. Signs
// add light to every ray that passes near them, which reads as glow.
const BLOCK = 7.;

struct Hit { t: f32, kind: i32, glow: vec3f }
fn building(id: f32, side: f32) -> vec3f { // front x, height, seed
	let h = hash(vec2f(id, side * 17. + 40.));
	return vec3f(3.9 + 1.5 * hash(vec2f(id, side * 5. + 9.)), 7. + h * h * 26., h);
}
fn neon_color(h: f32) -> vec3f {
	if (h < .30) { return vec3f(1., .06, .42); }
	if (h < .58) { return vec3f(.05, .75, 1.); }
	if (h < .80) { return vec3f(1., .42, .05); }
	return vec3f(.50, .16, 1.);
}
// Vertical sign standing out from each front: distance to its slab.
fn sign_at(id: f32, side: f32) -> vec4f {
	let b = building(id, side);
	return vec4f(side * (b.x - .62), 2.9 + 3. * hash(vec2f(id, side + 71.)), (id + .28 + .4 * b.z) * BLOCK, 1.1 + 1.1 * hash(vec2f(id, side + 3.)));
}
fn sign_distance(p: vec3f, s: vec4f) -> f32 {
	let q = abs(p - s.xyz) - vec3f(.48, s.w, .07);
	return length(max(q, vec3f(0.))) + min(max(q.x, max(q.y, q.z)), 0.);
}
// Traffic: one car per lane every 34 m. Position in car space, and direction.
fn car_space(p: vec3f) -> vec4f {
	let way = select(-1., 1., p.x > 0.);
	let run = p.z - way * u.time * 7.5 + way * 9.;
	return vec4f(p.x - way * 1.55, p.y - .62, (run - 34. * round(run / 34.)) * way, way);
}
fn smax(a: f32, b: f32, k: f32) -> f32 { let h = max(k - abs(a - b), 0.) / k; return max(a, b) + h * h * k * .25; }
// Seen from the side: hood, raked glass, roof, short tail. Front is +z.
fn car_top(z: f32) -> f32 { return .13 - .08 * smoothstep(.8, 2., z) + .50 * smoothstep(-1.80, -.60, z) * smoothstep(1.10, .10, z); }
fn car(p: vec3f) -> f32 {
	let q = car_space(p).xyz;
	let far = length(max(abs(q) - vec3f(.9, .7, 2.1), vec3f(0.)));
	if (far > .4) { return far; }
	let wide = .82 - .20 * smoothstep(.10, .60, q.y) - .12 * smoothstep(1.1, 2., abs(q.z));
	var d = smax(abs(q.x) - wide, q.y - car_top(q.z), .14);
	d = smax(d, max(abs(q.z) - 1.98, -q.y - .36), .10);
	let w = length(vec2f(abs(q.z) - 1.24, q.y + .31));
	d = max(d, min(.37 - w, abs(q.x) - .56));
	return min(d * .55, max(w - .31, abs(abs(q.x) - .70) - .11) * .9);
}
fn capsule(p: vec3f, a: vec3f, b: vec3f) -> f32 {
	let ab = b - a;
	return length(p - a - ab * clamp(dot(p - a, ab) / dot(ab, ab), 0., 1.));
}
// Walkers under umbrellas on both pavements. Returns distance, and 1 on cloth.
fn walker(p: vec3f) -> vec2f {
	let side = select(-1., 1., p.x > 0.);
	let run = p.z / 4.3 + side * u.time * .22 + side * 7.;
	let id = floor(run) + side * 91.;
	if (hash(vec2f(id, 2.)) < .45) { return vec2f(1., 0.); }
	let q = vec3f(p.x - side * (3.25 + .50 * hash(vec2f(id, 5.))), p.y, (fract(run) - .5) * -4.3 * side);
	let far = length(vec3f(q.x, max(abs(q.y - 1.) - .6, 0.), q.z)) - .75;
	if (far > .4) { return vec2f(far, 0.); }
	let pace = sin(u.time * 5. + id * 3.) * sign(q.x);
	let leg = capsule(vec3f(abs(q.x), q.y, q.z), vec3f(.075, .06, .26 * pace), vec3f(.08, .82, 0.)) - .052;
	let up = clamp((q.y - .58) / .74, 0., 1.);
	let coat = smax(length(vec2f(q.x, q.z * 1.4)) - mix(.215, .130, up), abs(q.y - .95) - .42, .10);
	let shoulders = length((q - vec3f(0., 1.30, 0.)) * vec3f(1., 1.3, 1.45)) - .200;
	let head = min(length((q - vec3f(0., 1.60, .01)) * vec3f(1.1, .85, .95)) - .105, length((q - vec3f(0., 1.45, 0.)) * vec3f(1., 1.6, 1.1)) - .115);
	let arm = capsule(q, vec3f(.18, 1.30, 0.), vec3f(.13, 1.16, .19)) - .042;
	let pole = capsule(q, vec3f(.13, 1.12, .19), vec3f(.05, 1.88, .05)) - .010;
	let o = q - vec3f(.05, 1.28, .05); // held low, over the head
	let cloth = max(abs(length(o * vec3f(1., 1.12, 1.)) - .62) - .010, .27 + .025 * cos(atan2(o.z, o.x) * 8.) - o.y);
	let body = min(min(leg, min(coat, shoulders)), min(min(head, arm), pole));
	return vec2f(min(body, cloth) * .75, step(cloth, body));
}
fn canopy(p: vec3f, b: vec3f, id: f32) -> f32 {
	let q = vec3f(abs(p.x) - b.x + .35, p.y - 2.75, p.z - (id + .5) * BLOCK);
	let slab = max(max(abs(q.x) - .50, abs(q.y) - .09), abs(q.z) - BLOCK * .44);
	// A few boxes on the wall: air conditioning, mostly in shadow.
	let c = floor(vec2f(p.z * .55, p.y * .42));
	let g = (fract(vec2f(p.z * .55, p.y * .42)) - .5) / vec2f(.55, .42);
	let unit = max(max(abs(g.x) - .34, abs(g.y) - .24), abs(abs(p.x) - b.x + .10) - .22);
	return min(slab, select(1., unit, hash(c + b.z * 31.) > .74 && p.y > 3.4 && p.y < b.y - 1.));
}
fn march(from_: vec3f, d: vec3f, steps: i32) -> Hit {
	var t = .02;
	var glow = vec3f(0.);
	for (var i = 0; i < steps; i++) {
		let p = from_ + d * t;
		let id = floor(p.z / BLOCK);
		let side = select(-1., 1., p.x > 0.);
		let b = building(id, side);
		let q = vec3f(b.x - abs(p.x), p.y - b.y, abs(p.z - (id + .5) * BLOCK) - BLOCK * .47);
		var wall = max(max(q.x, q.y), q.z);
		if (wall < 1.3) { wall = min(wall, canopy(p, b, id) * .9); }
		let s = sign_at(id, side);
		let panel = sign_distance(p, s);
		let auto_ = select(9., car(p), p.y < 2.2 || d.y < 0.);
		let flicker = 1. - .7 * step(.93, hash(vec2f(floor(u.time * 9.), id + side)));
		let people = select(9., walker(p).x, p.y < 2.5 && abs(p.x) > 2.2);
		let h = min(min(wall, panel), min(auto_, people));
		let edge = BLOCK * .5 - abs(p.z - (id + .5) * BLOCK);
		let dt = clamp(min(h, edge + .15), .012 + .002 * t, 3.);
		glow += neon_color(hash(vec2f(id, side + 23.))) * flicker * dt * .030 / (.05 + panel * panel);
		if (h < .002 + .0008 * t && people <= h) { return Hit(t, 4, glow); }
		if (h < .002 + .0008 * t) { return Hit(t, select(select(3, 1, wall < auto_), 2, panel < min(wall, auto_)), glow); }
		t += dt;
		if (t > 130. || p.y > 40.) { break; }
	}
	return Hit(130., 0, glow);
}
// Bent glass tubes in the shape of made-up letters: distance to the nearest.
fn glyph(p: vec2f, seed: f32) -> f32 {
	let cell = floor(p.y);
	let q = fract(p);
	var d = 9.;
	for (var i = 0; i < 4; i++) {
		let k = vec2f(cell * 7. + f32(i), seed);
		let at = .15 + .233 * f32(i);
		let a = .14 + .23 * step(.68, hash(k + 3.));
		let b = .86 - .23 * step(.68, hash(k + 5.));
		if (hash(k) > .32) { d = min(d, length(vec2f(q.x - clamp(q.x, a, b), q.y - at))); }
		if (hash(k + 9.) > .55) { d = min(d, length(vec2f(q.x - at, q.y - clamp(q.y, a, b)))); }
	}
	return d;
}
// Interior mapping: a box of space behind a flat pane, found with arithmetic
// alone. Returns where the ray ends and what it met: 0 back, 1 side, 2 floor
// or ceiling. `o` is the point on the glass, z runs inward.
fn room(o: vec3f, d: vec3f, size: vec3f) -> vec4f {
	let t = (select(vec3f(0.), size, d > vec3f(0.)) - o) / d;
	let far = min(t.x, min(t.y, t.z));
	return vec4f(o + d * far, select(select(2., 1., t.x <= far), 0., t.z <= far));
}
fn shelves(at: vec2f) -> vec3f {
	let q = at * vec2f(6.5, 2.6);
	let slot = floor(q);
	let f = fract(q);
	let size = vec2f(.30 + .18 * hash(slot), .35 + .5 * hash(slot + 9.));
	let item = step(abs(f.x - .5), size.x) * step(f.y, size.y) * step(.18, hash(slot + 4.));
	let hue = (.52 + .45 * cos(TAU * (hash(slot + 21.) + vec3f(0., .33, .67)))) * vec3f(1., .85, .70) * (.5 + .8 * step(.4, noise(q * vec2f(6., 9.))));
	return mix(vec3f(.045, .035, .032), hue * .5, item) + vec3f(.30, .26, .22) * smoothstep(.10, .04, f.y);
}
fn shop_inside(o: vec3f, d: vec3f, key: vec2f, hue: vec3f) -> vec3f {
	let size = vec3f(BLOCK / 3., 2.45, 2.6);
	let r = room(o, d, size);
	let light = (.30 + .70 * r.y / size.y) * (1. - .22 * r.z / size.z);
	let stocked = step(.40, hash(key + 31.));
	let plain = mix(vec3f(.20, .13, .09), hue * .22 + .05, step(.5, hash(key + 33.)));
	// Rooms without shelves get panelling and framed prints.
	let q_ = select(r.xy, r.zy, r.w == 1.);
	let card = floor(vec2f(q_.x * 1.5, 0.));
	let inset = abs(vec2f(fract(q_.x * 1.5) - .5, (q_.y - 1.5) * .9));
	let print = vec3f(.50) + .45 * cos(TAU * (hash(card + key) + vec3f(0., .33, .67)) + q_.y * 5. * hash(card + 3.));
	var papered = plain * (.80 + .20 * step(.5, fract(q_.x * 7.)));
	papered = mix(papered, vec3f(.055, .035, .028) * (.7 + .5 * step(.08, abs(fract(q_.x * 3.) - .5))), step(q_.y, .95));
	papered = mix(papered, select(vec3f(.02), print * .42, max(inset.x - .22, inset.y - .34) < -.03), step(max(inset.x - .22, inset.y - .34), 0.) * step(.3, hash(card + key + 5.)));
	var c = mix(papered, shelves(select(r.xy, r.zy + 3., r.w == 1.)), stocked) * light;
	if (r.w == 2.) {
		let tile = floor(r.xz * 2.2);
		let tubes = smoothstep(.10, .06, abs(fract(r.x / size.x * 2.) - .5)) * step(.3, r.z) * step(r.z, 2.3);
		c = select(vec3f(.05, .045, .05) * (.6 + .5 * abs((tile.x + tile.y) % 2.)), vec3f(.12) + vec3f(1.9, 1.7, 1.45) * tubes, r.y > 1.);
	}
	// Somebody browsing, halfway in.
	let k = o + d * ((1. - o.z) / d.z);
	let there = size.x * (.5 + .28 * sin(u.time * .2 + key.x * 5. + key.y));
	let q = vec2f(k.x - there, k.y);
	let man = min(min(length((q - vec2f(0., 1.60)) * vec2f(1.1, .9)) - .11, length((q - vec2f(0., 1.28)) * vec2f(1., 1.5)) - .21), max(abs(q.x) - .19 + .03 * q.y, abs(q.y - .68) - .62));
	let cut = .5 + .5 * clamp(q.x * 5., -1., 1.); // lit from the street side
	let shirt = mix(mix(vec3f(.014, .015, .024), vec3f(.022, .020, .026), step(q.y, 1.42) * step(.8, q.y)), vec3f(.10, .055, .035), step(1.46, q.y) * step(q.y, 1.62)) * (.5 + cut);
	c = mix(c, shirt, smoothstep(.012, -.012, man) * step(.35, hash(key + 9.)) * step(1., r.z));
	return c * mix(vec3f(1.), hue * 1.4 + .25, .30) * 1.5;
}
fn home_inside(o: vec3f, d: vec3f, size: vec3f, warm: vec3f, key: f32) -> vec3f {
	let r = room(o, d, size);
	let to = (r.xyz - size * vec3f(.5, .86, .5));
	let light = .10 + .95 / (1. + 5. * dot(to, to));
	let furniture = step(r.y, size.y * (.18 + .34 * noise(vec2f(r.x * 2.6 / size.x, key * 31.)))) * step(r.w, .5);
	let shade = select(select(1., .35, r.y < .5 * size.y), .72, r.w == 1.);
	// Curtains gathered at both sides of the pane, and a print on the far wall.
	let fold = min(o.x, size.x - o.x) / size.x + .03 * sin(o.y * 5. + key * 20.);
	let print = step(max(abs(r.x / size.x - .62), abs(r.y / size.y - .58) * .8), .11) * step(r.w, .5);
	let c = warm * light * select(1., shade, r.w > .5) * (1. - .78 * furniture) * (1. - .7 * print);
	return mix(warm * vec3f(.30, .22, .20) * (.7 + .3 * sin(o.x * 70.)), c, smoothstep(.13, .15, fold));
}
fn mirrored_street(r: vec3f, p: vec3f) -> vec3f {
	let a = r.z * 3.5 + p.z * .25;
	let strip = smoothstep(.55, .78, noise(vec2f(a * 1.7, r.y * 2.5)));
	return night(r) * 1.6 + neon_color(hash(vec2f(floor(a), sign(r.x)))) * strip * smoothstep(.10, .40, abs(r.x)) * smoothstep(-.15, .2, r.y) * .9;
}
fn surface(p: vec3f, d: vec3f, hit: Hit) -> vec3f {
	let id = floor(p.z / BLOCK);
	let side = select(-1., 1., p.x > 0.);
	let b = building(id, side);
	if (hit.kind == 2) {
		let s = sign_at(id, side);
		let hue = neon_color(hash(vec2f(id, side + 23.)));
		let q = vec2f((p.x - s.x) / .96 + .5, (p.y - s.y + s.w) / .96);
		let tube = min(glyph(q, id + side * 9.), min(abs(.45 - abs(p.x - s.x)), abs(s.w - .05 - abs(p.y - s.y))));
		let soft = .012 + hit.t * .0012;
		return vec3f(.010, .010, .014) + hue * (1.7 * smoothstep(.040 + soft, .030 - soft, tube) + .34 * exp(-tube * 13.)) + vec3f(.9) * smoothstep(.020 + soft, .010 - soft, tube);
	}
	let s = sign_at(id, side);
	let to = s.xyz - p;
	let spill = neon_color(hash(vec2f(id, side + 23.)));
	if (hit.kind == 4) {
		let w = walker(p);
		let e = vec2f(.01, 0.);
		let n = normalize(vec3f(walker(p + e.xyy).x, walker(p + e.yxy).x, walker(p + e.yyx).x) - w.x);
		let edge = pow(1. - max(dot(-d, n), 0.), 3.);
		let who = floor(p.z / 4.3 + side * u.time * .22 + side * 7.);
		let hue = neon_color(hash(vec2f(who, 7.)));
		let shop = neon_color(hash(vec2f(id, side + 61.)));
		let light = spill * (max(dot(n, normalize(to)), 0.) + .12) / (.5 + .14 * dot(to, to)) * 1.1 + (shop * .5 + .25) * max(n.x * side, 0.) * .7 + vec3f(.07, .05, .09) * (.6 + .4 * n.y);
		let wool = mix(vec3f(.04, .04, .055), vec3f(.13, .09, .055), hash(vec2f(who, 12.)));
		let body = wool * light + edge * light * .16;
		return mix(body, hue * (.07 + .16 * smoothstep(1.9, 1.5, p.y)) + light * .15 + vec3f(.5) * pow(max(dot(reflect(d, n), normalize(to)), 0.), 24.) * spill, w.y);
	}
	if (hit.kind == 3) {
		let q = car_space(p);
		let e = vec2f(.012, 0.);
		let n = normalize(vec3f(car(p + e.xyy), car(p + e.yxy), car(p + e.yyx)) - car(p));
		let seed = hash(vec2f(round((p.z - q.w * u.time * 7.5 + q.w * 9.) / 34.), q.w * 3.));
		var paint = mix(vec3f(.018, .020, .028), mix(vec3f(.22, .014, .02), vec3f(.02, .08, .12), step(.7, seed)), step(.35, seed));
		let w = length(vec2f(abs(q.z) - 1.24, q.y + .31));
		let glass = step(.17, q.y) * step(q.y, .55);
		let tyre = step(w, .32) * step(.55, abs(q.x));
		let fresnel = .05 + .95 * pow(1. - max(dot(-d, n), 0.), 5.);
		let shine = mirrored_street(reflect(d, n), p) * mix(mix(.22, .40, glass), 1., fresnel) * (1. - .85 * tyre);
		let light = spill * (max(dot(n, normalize(to)), 0.) + .10) / (.5 + .14 * dot(to, to)) * 3. + vec3f(.10, .07, .12) * (.5 + .5 * n.y);
		var c = mix(paint, vec3f(.006), max(glass, tyre)) * light + shine;
		// Grille, number plate and a dark sill break up the body.
		let nose = step(1.75, abs(q.z)) * (1. - max(smoothstep(.02, .0, abs(q.y + .22) - .055) * step(abs(q.x), .52) * .92, 0.));
		c *= mix(1., nose, step(1.75, abs(q.z))) * mix(.35, 1., smoothstep(-.33, -.27, q.y));
		c += vec3f(.22, .20, .15) * step(abs(q.x), .17) * step(abs(q.y + .22), .04) * step(1.75, abs(q.z));
		c += vec3f(.25) * tyre * smoothstep(.20, .17, w) * (.3 + .7 * step(.5, fract(atan2(q.y + .31, abs(q.z) - 1.24) * 5. / TAU)));
		let head = smoothstep(.17, .10, length((vec2f(abs(q.x), q.y) - vec2f(.55, -.06)) * vec2f(1., 2.)));
		let bar = smoothstep(.045, .025, abs(q.y - .02)) * step(abs(q.x), .72);
		return c + select(select(vec3f(0.), vec3f(3.2, .10, .05) * bar, q.z < -1.7), vec3f(3.4, 3.2, 2.8) * head, q.z > 1.6);
	}
	let front = abs(abs(p.x) - b.x) < .06;
	// Each building has its own window shape, and floors that are mostly dark.
	let style = hash(vec2f(id, side + 131.));
	let grid = select(select(vec2f(1.55, 1.15), vec2f(.62, 1.10), style < .55), vec2f(2.6, .86), style < .25);
	let w = vec2f(select(p.x, p.z, front), p.y - .30) * grid;
	let cell = floor(w);
	let f = fract(w);
	let bars = select(1., smoothstep(.0, .012, abs(fract(f.x * 4.) - .5) - .03), style < .55 && style >= .25);
	let pane = smoothstep(.10, .13, f.x) * smoothstep(.90, .87, f.x) * smoothstep(.22, .25, f.y) * smoothstep(.86, .83, f.y) * bars;
	let on = step(mix(.58, .92, hash(vec2f(cell.y, b.z * 77.))), hash(cell + b.z * 91.));
	let warm = mix(mix(vec3f(1., .52, .20), vec3f(1., .74, .46), hash(cell + 3.)), vec3f(.30, .62, 1.), step(.80, hash(cell + 5.)));
	let deep = vec3f(select(d.x, d.z, front), d.y, abs(select(d.z, d.x, front))) + 1e-5;
	let blind = step(hash(cell + 17.) * .75 + .2, f.y) * step(.4, hash(cell + 19.));
	let size = vec3f(1. / grid, 1.8);
	let room_ = mix(home_inside(vec3f(f * size.xy, 0.), deep, size, warm, hash(cell + 23.)), warm * .16 * (.8 + .2 * sin(f.y * 90.)), blind);
	let stain = .55 + .9 * fbm(vec2f(w.x * 1.7, p.y * .35 + b.z * 40.), 4);
	let ledge = smoothstep(.06, .0, f.y) + .5 * smoothstep(.04, .0, abs(f.y - .20));
	let wall_color = mix(vec3f(.016, .018, .030), vec3f(.040, .030, .036), b.z) * stain * (1. + 1.2 * ledge);
	var c = mix(wall_color, on * room_ * .95 + (1. - on) * vec3f(.004, .008, .016), pane);
	// Street level: a lit shop front behind glass, under a glowing canopy edge.
	if (p.y < 2.95) {
		let shop = neon_color(hash(vec2f(id, side + 61.)));
		let bay = fract(p.z / BLOCK * 3.);
		let glass = smoothstep(.04, .06, bay) * smoothstep(.96, .94, bay) * smoothstep(.35, .40, p.y) * smoothstep(2.35, 2.30, p.y);
		let open_ = step(.25, hash(vec2f(floor(p.z / BLOCK * 3.), id + 3.)));
		c = mix(vec3f(.014, .015, .022) * stain, shop_inside(vec3f(bay * BLOCK / 3., p.y, 0.), deep, vec2f(floor(p.z / BLOCK * 3.), id), shop) * mix(.03, 1., open_) + vec3f(.006), glass * step(p.y, 2.6) * step(.5, f32(front)));
		c += shop * (1.9 * smoothstep(.05, .02, abs(p.y - 2.75)) * step(abs(p.x), b.x - .80) + .10 * exp(-(2.66 - min(p.y, 2.66)) * 1.4) * step(p.y, 2.66));
	}
	return c + spill * .16 / (.5 + dot(to, to)) * (.5 + stain);
}
fn hologram(eye: vec3f, d: vec3f, reach: f32) -> vec3f {
	// A turning globe of light above the street, its far side showing through.
	let R = 2.6;
	let center = vec3f(0., 9., eye.z - (eye.z % 42.) + 34. + select(0., 42., eye.z % 42. > 26.));
	let to = center - eye;
	let along = dot(to, d);
	if (along < 0. || along > reach) { return vec3f(0.); }
	let gap2 = dot(to, to) - along * along;
	var sum = vec3f(.05, .45, 1.) * .16 * exp(-abs(sqrt(gap2) - R) * 3.);
	let inside = sqrt(max(R * R - gap2, 0.));
	if (inside > 0.) {
		for (var i = 0; i < 2; i++) {
			let p = eye + d * (along + inside * (f32(i) * 2. - 1.)) - center;
			let xz = turn(u.time * .35) * p.xz;
			let n = vec3f(xz.x, p.y, xz.y) / R;
			let land = smoothstep(.46, .52, fbm3(n * 1.9 + 3., 4));
			let mesh = vec2f(atan2(n.z, n.x) / TAU * 12., asin(clamp(n.y, -1., 1.)) / 3.1416 * 7.);
			let line = max(smoothstep(.12, .02, abs(fract(mesh.x) - .5)) * sqrt(1. - n.y * n.y), smoothstep(.12, .02, abs(fract(mesh.y) - .5)));
			sum += (vec3f(.04, .55, 1.) * line * .30 + vec3f(1., .16, .60) * land * .55) * select(.25, 1., i == 0) * (.8 + .2 * sin(p.y * 24. - u.time * 6.));
		}
	}
	return sum;
}
// Cables across the street with paper lanterns, as thin planes.
fn cables(from_: vec3f, d: vec3f, reach: f32) -> vec4f { // light, cover
	var c = vec4f(0.);
	let first = floor(from_.z / 9.) + 1.;
	for (var i = 0; i < 7; i++) {
		let row = first + f32(i);
		let t = (row * 9. - from_.z) / d.z;
		if (t < 0. || t > reach) { break; }
		let p = from_ + d * t;
		if (abs(p.x) > 5. || p.y > 9.) { continue; }
		let high = 5.4 + 1.3 * hash(vec2f(row, 3.));
		let line = high + p.x * p.x * .035 + p.x * (hash(vec2f(row, 5.)) - .5) * .25;
		let wire = smoothstep(.012 + t * .0012, .006, abs(p.y - line));
		let k = clamp(round(p.x / 1.1), -3., 3.);
		let hang = vec2f(k * 1.1, high + k * k * 1.21 * .035 + k * 1.1 * (hash(vec2f(row, 5.)) - .5) * .25 - .26);
		let q = (p.xy - hang) / vec2f(.17, .21);
		let r = length(q);
		let hue = mix(vec3f(1., .20, .06), vec3f(1., .52, .16), step(.6, hash(vec2f(row, 8.))));
		let paper = smoothstep(1., .92, r) * (.55 + .45 * abs(sin(q.x * 7.))) * (1.1 - .3 * r);
		let lit = hue * (paper * 1.5 + .020 / (r * r * .4 + .12)) * exp(-t * .018);
		c = vec4f(c.rgb + (1. - c.a) * lit, max(c.a, max(wire * .9, smoothstep(1., .92, r))));
	}
	return c;
}
fn night(d: vec3f) -> vec3f { return mix(vec3f(.16, .045, .15), vec3f(.008, .012, .035), smoothstep(-.02, .55, d.y)); }
fn city(from_: vec3f, d: vec3f, steps: i32) -> vec4f {
	let hit = march(from_, d, steps);
	var c = night(d);
	if (hit.kind > 0) { c = mix(c, surface(from_ + d * hit.t, d, hit), exp(-hit.t * .016)); }
	if (d.z > .05) {
		let line = cables(from_, d, hit.t);
		c = c * (1. - line.a) + line.rgb;
	}
	return vec4f(c + hit.glow * .42 + hologram(from_, d, hit.t), hit.t);
}
fn image(uv: vec2f) -> vec3f {
	let eye = vec3f(sin(u.time * .11) * .9, 1.55, u.time * 1.3 + 3.);
	let d = ray(uv, u.look.x, u.look.y + .10, 1.15);
	let seen = city(eye, d, 120);
	var c = seen.rgb;
	let street = select(1e4, -eye.y / d.y, d.y < 0.);
	if (street < seen.a) {
		let p = eye + d * street;
		let puddle = smoothstep(.40, .56, fbm(p.xz * .55, 4));
		// Rings from raindrops.
		var ring = vec2f(0.);
		for (var k = 0; k < 2; k++) {
			let q = p.xz * 2.4 + f32(k) * 5.3;
			let id = floor(q);
			let age = fract(u.time * .9 + hash(id + f32(k) * 7.));
			let o = fract(q) - .5;
			let r = length(o);
			ring += o / (r + .01) * sin((r - age * .5) * 60.) * smoothstep(.07, 0., abs(r - age * .5)) * (1. - age);
		}
		// Asphalt smears a reflection toward you far more than sideways.
		let rough = (vec2f(noise(p.xz * 19.), noise(p.xz * 19. + 7.)) - .5) * mix(vec2f(.022, .34), vec2f(.003, .010), puddle) + ring * .030 * puddle * smoothstep(18., 4., street);
		let r = normalize(vec3f(d.x + rough.x, abs(d.y) + .002, d.z + rough.y));
		let mirror = city(p + vec3f(0., .01, 0.), r, 70).rgb;
		let shine = mix(.24, .80, puddle) * (.30 + .70 * pow(1. - abs(d.y), 3.));
		let worn = .4 + .6 * noise(p.xz * 5.);
		let curb = smoothstep(.10, .06, abs(abs(p.x) - 3.05));
		let lane = (smoothstep(.09, .06, abs(p.x)) * step(.5, fract(p.z * .22)) * .10 + curb * .035) * worn;
		// Headlights lie on the road ahead of each car.
		let q = car_space(p);
		let ahead = q.z - 1.9;
		let beam = smoothstep(0., 1.2, ahead) * exp(-ahead * .32) * exp(-pow(q.x / (.55 + .16 * ahead), 2.));
		let road = vec3f(.010, .011, .016) * (.7 + .6 * noise(p.xz * 14.)) + lane;
		c = mix(road + (road * 9. + .03) * vec3f(1., .92, .78) * beam, mirror, shine);
	}
	// Rain, in three depths.
	for (var k = 1; k < 4; k++) {
		let s = f32(k);
		let q = vec2f(uv.x * 17. * s + uv.y * 1.2, uv.y * 1.3 * s + u.time * (5.5 + s));
		let id = floor(q);
		let x = abs(fract(q.x) - .5 - (hash(id) - .5) * .7);
		c += vec3f(.42, .50, .68) * smoothstep(.05, 0., x) * step(.72, hash(id + 3.)) * smoothstep(0., .5, fract(q.y)) * smoothstep(1., .6, fract(q.y)) * .10 / s;
	}
	return c * 1.25;
}

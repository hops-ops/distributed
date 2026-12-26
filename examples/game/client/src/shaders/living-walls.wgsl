// Gray-Scott reaction-diffusion: two chemicals, one rule, repeated. The rates
// drift across the wall, so spots, mazes and coral meet. The result is carved
// into a flooded passage as real depth. Paint to seed more.
const DEPTH = .070;
const FLOOR = -.80;
const TOP = .92;
const TILE = vec2f(.25, .5); // the grid covers 4 by 2 meters

fn camera() -> vec3f { return vec3f(u.time * .012, -.08, -1.25); }
fn view(uv: vec2f) -> vec3f { return ray(uv, u.look.x + .34, u.look.y - .06, 1.6); }
fn wall_at(from_: vec3f, d: vec3f) -> vec2f { return (from_ + d * (-from_.z / max(d.z, .0005))).xy; }
fn zone_of(p: vec2f) -> f32 { return .5 + .5 * sin(p.x * TAU + sin(p.y * TAU) * 1.2); }

@fragment fn step_state(@builtin(position) at: vec4f) -> @location(0) vec4f {
	let n = vec2i(textureDimensions(state));
	let q = vec2i(at.xy);
	let uv = at.xy / vec2f(n);
	if (u.index < 1.) {
		let seed = step(.80, noise(uv * vec2f(68., 34.))) * step(.35, hash(floor(uv * vec2f(180., 90.))));
		return vec4f(1. - seed * .5, seed * .5, 0., 1.);
	}
	let here = textureLoad(state, q, 0);
	var sum = -here.rg;
	for (var y = -1; y < 2; y++) {
		for (var x = -1; x < 2; x++) {
			if (x == 0 && y == 0) { continue; }
			let w = select(.05, .2, x == 0 || y == 0);
			sum += w * textureLoad(state, (q + vec2i(x, y) + n) % n, 0).rg;
		}
	}
	let zone = zone_of(uv);
	let feed = mix(.0367, .0545, zone);
	let kill_ = mix(.0615, .0620, zone);
	let made = here.r * here.g * here.g;
	var next = here.rg + vec2f(sum.r - made + feed * (1. - here.r), sum.g * .5 + made - (feed + kill_) * here.g);
	let touch = wall_at(camera(), view(u.pointer)) * TILE - uv;
	let gap = length((touch - round(touch)) / TILE);
	next.g = max(next.g, u.press * .6 * smoothstep(.045, .016, gap));
	// Blue remembers slowly, so growth that is still new can glow.
	return vec4f(clamp(next, vec2f(0.), vec2f(1.)), mix(here.b, next.g, .0012), 1.);
}
fn relief(p: vec2f) -> f32 { return smoothstep(.05, .36, textureSampleLevel(state, smooth_repeat, p * TILE, 0.).g); }
// Growth plus the pores on it.
fn height(p: vec2f, near: f32) -> f32 {
	let h = relief(p);
	let pore = cells(p * 46.);
	return h * (1. - .10 * near * smoothstep(.34, .10, pore.x) * step(.45, pore.z)) + .05 * near * noise(p * 60.) * (1. - h);
}
// Light thrown up onto the stone by the moving water.
fn caustics(p: vec2f) -> f32 {
	let q = p * vec2f(3.4, 2.2) + vec2f(noise(p * 2.1 + u.time * .22), noise(p * 2.1 - u.time * .19)) * 1.3;
	return pow(1. - cells(q + u.time * vec2f(.05, .12)).y, 7.) * smoothstep(1.2, -.4, p.y - FLOOR);
}
fn coral(from_: vec3f, d: vec3f) -> vec4f { // color, distance
	let enter = (-DEPTH - from_.z) / d.z;
	let leave = -from_.z / d.z;
	var before = enter;
	var t = enter;
	for (var i = 0; i < 26; i++) {
		let p = from_ + d * t;
		if (p.z > -DEPTH * relief(p.xy)) { break; }
		before = t;
		t += (leave - enter) / 26.;
	}
	for (var i = 0; i < 5; i++) {
		let mid = (before + t) * .5;
		let p = from_ + d * mid;
		if (p.z > -DEPTH * relief(p.xy)) { t = mid; } else { before = mid; }
	}
	let p = from_ + d * t;
	let h = relief(p.xy);
	let near = smoothstep(3.4, 1.2, t);
	let e = mix(.008, .0035, near);
	let hh = height(p.xy, near);
	let n = normalize(vec3f((hh - height(p.xy + vec2f(e, 0.), near)) * DEPTH, (hh - height(p.xy + vec2f(0., e), near)) * DEPTH, -e));
	let lamp = vec3f(wall_at(camera(), view(u.pointer)), -.50) + vec3f(sin(u.time * .7), cos(u.time * .9), 0.) * .02;
	let to = lamp - p;
	let l = normalize(to);
	var shade = 1.;
	for (var i = 1; i < 9; i++) {
		let q = p + l * f32(i) * .018;
		shade = min(shade, smoothstep(.026, .0, q.z + DEPTH * relief(q.xy)));
	}
	shade = clamp(shade, 0., 1.);
	var around = 0.;
	for (var i = 0; i < 6; i++) { around += relief(p.xy + vec2f(cos(f32(i) * 1.047), sin(f32(i) * 1.047)) * .035) / 6.; }
	let ao = mix(.18 + .82 * (1. - around), 1., h * h);
	let zone = zone_of(p.xy * TILE);
	let crown = mix(vec3f(.90, .115, .165), vec3f(.95, .42, .10), smoothstep(.2, .9, zone + .25 * noise(p.xy * 5.) - .12));
	let pit = mix(vec3f(.020, .055, .062), vec3f(.05, .032, .075), zone) * (.6 + .8 * fbm(p.xy * 22., 3));
	let albedo = mix(pit, crown * (.45 + .75 * h), smoothstep(.15, .7, h));
	let fall = .42 / (.12 + dot(to, to));
	let wrap = max((dot(n, l) + .35 * h) / (1. + .35 * h), 0.);
	let v = -d;
	let spec = pow(max(dot(n, normalize(l + v)), 0.), 90.) * 1.5 + pow(max(dot(n, normalize(l + v)), 0.), 14.) * .10;
	let rim = pow(1. - max(dot(n, v), 0.), 3.);
	var c = albedo * (vec3f(1., .80, .58) * wrap * shade * fall * 2.6 + (vec3f(.10, .19, .25) * (.45 + .35 * n.y) + vec3f(.16, .62, .60) * caustics(p.xy)) * ao) + spec * shade * fall * (.12 + .88 * h) * vec3f(1., .88, .72);
	c += mix(vec3f(.05, .45, .50), crown, .4) * rim * .10 * ao;
	// A slow pulse travels through the living parts.
	let wave = pow(.5 + .5 * sin(p.x * 2.1 + p.y * 1.3 + fbm(p.xy * 1.7, 3) * 5. - u.time * .9), 6.);
	let fresh = max(textureSampleLevel(state, smooth_repeat, p.xy * TILE, 0.).g - textureSampleLevel(state, smooth_repeat, p.xy * TILE, 0.).b, 0.);
	c += vec3f(.02, .60, .62) * (pow(1. - h, 3.) * around * around * (.03 + .62 * wave) + fresh * 3.);
	return vec4f(c, t);
}
fn masonry(p: vec3f, n: vec3f) -> vec3f {
	let q = select(p.xy, p.xz, abs(n.y) > .5) * vec2f(1.6, 7.);
	let row = floor(q.y);
	let b = vec2f(fract(q.x + .5 * (row % 2.)), fract(q.y));
	let joint = smoothstep(.0, .03, min(b.x, 1. - b.x)) * smoothstep(0., .10, min(b.y, 1. - b.y));
	return (.8 + .6 * smoothstep(.5, .7, fbm(p.xy * 3., 4))) * vec3f(.115, .125, .13) * (.45 + .9 * fbm(p.xy * 9. + p.z * 7., 5)) * (.35 + .65 * joint);
}
fn world(from_: vec3f, d: vec3f) -> vec4f {
	// The ledge over the wall, then the wall.
	let lamp = vec3f(wall_at(camera(), view(u.pointer)), -.50);
	if (d.z < .001) { return vec4f(vec3f(.004, .016, .021), 20.); }
	let wall = wall_at(from_, d);
	var c: vec3f;
	var t = -from_.z / d.z;
	if (d.y > 0. && wall.y > TOP - .02) {
		let under = (TOP - from_.y) / d.y;
		let front = (-.22 - from_.z) / d.z;
		var n = vec3f(0., 0., -1.);
		if (under > front && under < t) { t = under; n = vec3f(0., -1., 0.); } else { t = front; }
		let p = from_ + d * t;
		let to = lamp - p;
		c = masonry(p, n) * (vec3f(1., .80, .58) * max(dot(n, normalize(to)), 0.) * .42 / (.12 + dot(to, to)) * 2.6 + vec3f(.10, .19, .25) * .6);
	} else {
		let hit = coral(from_, d);
		c = hit.rgb;
		t = hit.a;
	}
	return vec4f(mix(vec3f(.004, .016, .021), c, exp(-t * t * .055)), t);
}
fn image(uv: vec2f) -> vec3f {
	let eye = camera();
	let d = view(uv);
	let pool = select(1e3, (FLOOR - eye.y) / d.y, d.y < 0.);
	let wall = select(1e3, -eye.z / d.z, d.z > .001);
	if (pool > wall) { return world(eye, d).rgb; }
	let p = eye + d * pool;
	let e = vec2f(noise(p.xz * 6. + u.time * .35), noise(p.xz * 6. - u.time * .3 + 9.)) - .5;
	let n = normalize(vec3f(e.x * .055, 1., e.y * .055));
	let r = reflect(d, n);
	let mirror = world(p, normalize(vec3f(r.x, max(r.y, .001), r.z))).rgb;
	let fresnel = .10 + .90 * pow(1. - max(dot(-d, n), 0.), 3.5);
	return mix(vec3f(.004, .016, .021), mirror, fresnel);
}

// Plankton that light up when the water moves. `state` holds a real ripple
// simulation: height, previous height, glow. Two swimmers cross it on their own.
const SPAN = 26.;
const EYE = vec3f(0., 1.9, -1.);
const MOON = vec3f(-.290, .275, .917);

fn view(uv: vec2f) -> vec3f { return ray(uv, u.look.x, u.look.y - .13, 1.5); }
fn patch_uv(p: vec2f) -> vec2f { return vec2f(p.x / SPAN + .5, p.y / SPAN); }
fn drop(at: vec2f, p: vec2f, size: f32) -> f32 {
	let d = (at - p) / size;
	return exp(-dot(d, d));
}
fn swimmer(k: f32) -> vec2f {
	let t = u.time * (.32 + .07 * k) + k * 2.6;
	return vec2f(sin(t) * 5.5, 9. + k * 3.5 + sin(t * 2.) * 2.4);
}
@fragment fn step_state(@builtin(position) at: vec4f) -> @location(0) vec4f {
	let q = vec2i(at.xy);
	let n = vec2i(textureDimensions(state));
	let here = textureLoad(state, q, 0);
	let e = vec2i(1, 0);
	let around = textureLoad(state, clamp(q + e, vec2i(0), n - 1), 0).r + textureLoad(state, clamp(q - e, vec2i(0), n - 1), 0).r
		+ textureLoad(state, clamp(q + e.yx, vec2i(0), n - 1), 0).r + textureLoad(state, clamp(q - e.yx, vec2i(0), n - 1), 0).r;
	let uv = at.xy / vec2f(n);
	let p = vec2f((uv.x - .5) * SPAN, uv.y * SPAN);
	var push = drop(p, swimmer(0.), .13) + drop(p, swimmer(1.), .17);
	let d = view(u.pointer);
	if (d.y < -.01) {
		let touch = (EYE - d * EYE.y / d.y).xz;
		push += drop(p, touch, .16) * (.45 + u.press);
	}
	let rim = min(min(uv.x, 1. - uv.x), min(uv.y, 1. - uv.y));
	let wave = ((here.r * 2. - here.g) + .24 * (around - 4. * here.r)) * .990 * smoothstep(0., .04, rim) - push * .010;
	let glow = max(here.b * .9955, clamp(abs(wave - here.r) * 21. + push * 1.2, 0., 1.4));
	return vec4f(wave, here.r, glow, 1.);
}

// A palm seen from the side: base at the origin, height 1.
fn palm(q: vec2f, lean: f32, soft: f32) -> f32 {
	if (abs(q.x - lean * .5) > .75 || q.y > 1.35 || q.y < 0.) { return 0.; }
	let sway = sin(u.time * .6 + lean * 9.) * .012;
	let wide = .019 - .009 * q.y + .012 * exp(-q.y * 14.);
	var ink = smoothstep(wide + soft, wide - soft, abs(q.x - (lean * q.y + sway) * q.y)) * step(q.y, 1.);
	let top = q - vec2f(lean + sway, 1.);
	for (var i = 0; i < 11; i++) {
		let a = f32(i) / 11. * TAU + lean * 4. + .2;
		let reach = cos(a) * (.44 + .07 * sin(a * 5.));
		let s = top.x / reach;
		if (s < 0. || s > 1.) { continue; }
		let rib = (.24 + .17 * sin(a)) * s - (.50 - .12 * sin(a * 2.)) * s * s;
		let leaflet = abs(fract(s * 15.) * 2. - 1.);
		let hang = (.115 * sin(pow(s, .7) * 3.1) + .004) * (.35 + .65 * leaflet);
		let below = rib - top.y;
		ink = max(ink, smoothstep(-soft, soft, below + .005) * smoothstep(soft, -soft, below - hang));
	}
	return ink;
}
// `soft`: how much rough water smears what it reflects.
fn sky(d: vec3f, soft: f32) -> vec3f {
	let facing = dot(d, MOON);
	var c = mix(vec3f(.020, .050, .088), vec3f(.0025, .006, .020), smoothstep(0., .55, d.y));
	let band = dot(d, normalize(vec3f(.62, .55, -.30)));
	let dust = fbm3(d * 5., 4);
	let lanes = smoothstep(.40, .62, fbm3(d * vec3f(9., 7., 9.) + dust * 2.5, 5));
	c += (vec3f(.050, .055, .095) * smoothstep(.25, .62, dust) + vec3f(.07, .045, .05) * pow(dust, 3.)) * (1. - .75 * lanes) * exp(-band * band * 20.) * smoothstep(.02, .3, d.y);
	c += stars(d) * smoothstep(.03, .25, d.y) * smoothstep(.02, 0., soft);
	// The moon, with its darker plains.
	let face = d - MOON * facing;
	let disk = smoothstep(.0262 + soft, .0252 - soft, length(face)) * step(0., facing);
	let plains = .55 + .45 * smoothstep(.30, .60, fbm(face.xy * 48. + 4.2, 3));
	c = mix(c, vec3f(.86, .92, 1.) * plains, disk * smoothstep(.02, 0., soft));
	c += vec3f(.62, .76, 1.) * (pow(max(facing, 0.), 420.) * .16 + pow(max(facing, 0.), 22.) * .030);
	let az = atan2(d.x, d.z);
	let far = .030 + .105 * fbm(vec2f(az * 3.5 + 4., 1.), 5);
	let near = -.02 + .13 * smoothstep(.28, 1.1, abs(az)) + .05 * fbm(vec2f(az * 16., 5.), 5) + .012 * noise(vec2f(az * 170., 2.));
	let e = .0016 + soft;
	c = mix(c, vec3f(.010, .022, .038), smoothstep(e, -e, d.y - far));
	// Moonlit mist lies between the two shores.
	c += vec3f(.020, .034, .050) * exp(-max(d.y, 0.) * 34.) * (.6 + .6 * fbm(vec2f(az * 5. - u.time * .02, d.y * 40.), 3));
	c = mix(c, vec3f(.0014, .0034, .0052), smoothstep(e, -e, d.y - near));
	if (d.z > .2) {
		let flat_ = d.xy / d.z;
		let grove = max(max(palm((flat_ - vec2f(.86, -.02)) / .52, -.22, .004 + soft), palm((flat_ - vec2f(1.10, -.02)) / .64, -.30, .004 + soft)),
			max(palm((flat_ - vec2f(-1.02, -.02)) / .56, .24, .004 + soft), palm((flat_ - vec2f(.70, -.01)) / .30, .16, .005 + soft)));
		c = mix(c, vec3f(.0012, .0026, .0036), grove);
	}
	return c;
}
// Somebody out late: a rowing boat with a lantern, on a plane facing us, so
// the same function also draws it in the water. Light, and cover.
const BOAT = vec3f(-3.5, 0., 11.);
fn boat(from_: vec3f, d: vec3f, reach: f32) -> vec4f {
	let t = (BOAT.z - from_.z) / d.z;
	if (t < 0. || t > reach) { return vec4f(0.); }
	let rock = sin(u.time * .8) * .025;
	let q = turn(rock) * ((from_ + d * t).xy - vec2f(BOAT.x, .03 * sin(u.time * 1.1)));
	if (abs(q.x) > 4. || abs(q.y) > 4.) { return vec4f(0.); }
	let soft = t * 2.2 / u.size.y;
	let sheer = .26 + .13 * q.x * q.x / 1.7;
	let hull = max(abs(q.x + .08) - 1.22 - .75 * q.y, max(q.y - sheer, -.12 - q.y));
	let post = max(abs(q.x + 1.02 - .06 * q.y) - .022, abs(q.y - .75) - .62);
	let hook = max(abs(q.x + .84) - .13, abs(q.y - 1.36) - .018);
	// A figure leaning over the side to look at the glow.
	let b = turn(-.42) * (q - vec2f(.30, .26));
	let body = length(vec2f(b.x, b.y - clamp(b.y, .05, .52))) - .155 + .05 * b.y;
	let head = min(length(b - vec2f(.04, .74)) - .115, max(abs(b.x - .04) - .27 + (b.y - .78) * 1.5, abs(b.y - .84) - .06)); // under a wide straw hat
	let on = smoothstep(soft, -soft, min(min(hull, min(post, hook)), min(body, head)));
	let lamp = q - vec2f(-.73, 1.20);
	let far = dot(lamp, lamp);
	let wood = vec3f(.55, .26, .10) * (.7 + .3 * step(.10, abs(fract(q.y * 7. + q.x * q.x * -.5) - .5)));
	let lit = select(vec3f(.50, .24, .12), wood, hull < min(body, head)) * vec3f(1., .60, .25) * .030 / (.10 + far) * smoothstep(1.5, -.5, q.x) + vec3f(.0018, .004, .007);
	return vec4f(lit * on + vec3f(1., .55, .18) * (smoothstep(.085 + soft, .085 - soft, max(abs(lamp.x) * 1.25, abs(lamp.y))) * 6. + .018 / (far + .012) * exp(-far * .9)), on);
}
// Slope of the swell in xy. In z, the roughness too fine to see from here.
fn swell(p: vec2f, reach: f32) -> vec3f {
	let footprint = reach * reach * .0011;
	var m = mat2x2f(.42, .17, -.17, .42);
	var out_ = vec3f(0.);
	var amp = .20;
	for (var i = 0; i < 6; i++) {
		let n = noised(m * p + u.time * vec2f(.23, -.17) * (1. + f32(i) * .35)).yz;
		let seen = smoothstep(1.1, .2, footprint * length(m[0]));
		out_ += vec3f((transpose(m) * n) * amp * seen, amp * amp * dot(m[0], m[0]) * .16 * (1. - seen * seen));
		m = mat2x2f(1.5, 1.1, -1.1, 1.5) * m;
		amp *= .42;
	}
	return out_;
}
fn fireflies(from_: vec3f, d: vec3f, reach: f32) -> vec3f {
	var sum = 0.;
	for (var i = 0; i < 26; i++) {
		let k = f32(i);
		let t = u.time * .22 + k * 7.1;
		let at = vec3f(sin(t + k) * 5. + (hash(vec2f(k, 1.)) - .5) * 9., .35 + hash(vec2f(k, 2.)) * 2. + sin(t * 2.3) * .3, 4. + hash(vec2f(k, 3.)) * 10. + cos(t * .8) * 1.5);
		let to = at - from_;
		let along = dot(to, d);
		let gap = length(to - d * along);
		let blink = pow(.5 + .5 * sin(u.time * (1.1 + hash(vec2f(k, 4.))) + k * 9.), 3.);
		sum += select(0., blink * .0011 / (gap * gap + .0005), along > 0. && along < reach);
	}
	return vec3f(1., .92, .24) * sum;
}
// Lanterns with a pulse, hanging below the surface. The view into the water
// is refracted, so they are seen from the side even at a low angle.
fn jellyfish(from_: vec3f, d: vec3f) -> vec3f {
	var sum = vec3f(0.);
	for (var i = 0; i < 7; i++) {
		let k = f32(i);
		let t = u.time * .12 + k * 2.1;
		let size = .26 + .16 * hash(vec2f(k, 22.));
		let beat = sin(u.time * 1.6 + k * 1.9);
		let at = vec3f((hash(vec2f(k, 21.)) - .5) * 7.5 + sin(t) * .8, -.62 - .5 * hash(vec2f(k, 24.)) + .05 * beat, 2.6 + k * 1.15 + cos(t * .8) * .6);
		let to = at - from_;
		let along = dot(to, d);
		if (along < 0.) { continue; }
		let off = from_ + d * along - at;
		let up = normalize(vec3f(0., 1., 0.) - d * d.y);
		let q = vec2f(dot(off, normalize(cross(up, d))), dot(off, up)) / size;
		if (abs(q.x) > 2.2 || abs(q.y) > 3.2) { continue; }
		let w = 1. + .12 * beat;
		let dome = length(vec2f(q.x / w, max(q.y, 0.) * 1.15 + min(q.y, 0.) * -2.4));
		let bell = smoothstep(1., .93, dome);
		let skin = bell * (.10 + .75 * pow(dome, 6.) + .55 * exp(-dot(q - vec2f(0., .25), q - vec2f(0., .25)) * 14.)) + bell * pow(.5 + .5 * cos(q.x / w * 11.), 6.) * .16;
		var strands = 0.;
		for (var j = 0; j < 5; j++) {
			let x = (f32(j) - 2.) * .34 * w + sin(q.y * 2.4 + u.time * 1.3 + f32(j) * 1.7 + k) * .10 * -q.y;
			strands += exp(-abs(q.x - x) * 26.) * smoothstep(-2.6 - .3 * f32(j % 3), -.3, q.y) * step(q.y, -.05);
		}
		let hue = mix(vec3f(.36, .12, 1.), vec3f(1., .14, .52), hash(vec2f(k, 23.)));
		sum += hue * (skin * 1.5 + strands * .34 + exp(-dot(q, q) * .55) * .09) * (.8 + .2 * beat) * exp(-along * .75);
	}
	return sum;
}
fn image(uv: vec2f) -> vec3f {
	let d = view(uv);
	let skiff = boat(EYE, d, select(1e3, -EYE.y / d.y, d.y < 0.));
	if (d.y > -.002) { return (sky(d, 0.) * (1. - skiff.a) + skiff.rgb + fireflies(EYE, d, 60.)) * 1.35; }
	let reach = -EYE.y / d.y;
	let p = (EYE + d * reach).xz;
	let q = patch_uv(p);
	let inside = step(0., q.x) * step(q.x, 1.) * step(0., q.y) * step(q.y, 1.);
	let tx = 1. / 1024.;
	let s = textureSampleLevel(state, smooth_repeat, q, 0.) * inside;
	let sx = textureSampleLevel(state, smooth_repeat, q + vec2f(tx, 0.), 0.).r * inside;
	let sy = textureSampleLevel(state, smooth_repeat, q + vec2f(0., tx), 0.).r * inside;
	let sea = swell(p, reach);
	let slope = sea.xy + clamp(vec2f(sx - s.r, sy - s.r) * 14. * smoothstep(26., 8., reach), vec2f(-.22), vec2f(.22));
	let n = normalize(vec3f(-slope.x, 1., -slope.y));
	var r = reflect(d, n);
	r = normalize(vec3f(r.x, abs(r.y) + .004, r.z));
	let fresnel = .02 + .98 * pow(1. - max(dot(-d, n), 0.), 5.);
	// The moon's path: how many of the unseen ripples tilt just right.
	let h = MOON - d;
	let miss = -h.xz / h.y - slope;
	let spread = .0034 + sea.z;
	let sparkle = .55 + 1.1 * pow(noise(p * 9. + u.time * vec2f(.9, .6)), 2.);
	let path = exp(-dot(miss, miss) / (2. * spread)) / spread * .0052 * sparkle;
	// Drawn out into threads by the current.
	let thread = turn(fbm(p * .6, 2) * 5.) * p;
	let grain = fbm(thread * vec2f(5., 19.) + u.time * .25, 4);
	let front = min(length(vec2f(sx - s.r, sy - s.r)) * 26., 1.);
	let glow = pow(s.b, 1.9) + front * front * smoothstep(.02, .3, s.b) * .9;
	let mote = p * 30.;
	let speck = smoothstep(.30, .05, length(fract(mote) - .5)) * step(.86, hash(floor(mote))) * (.5 + .5 * sin(u.time * 7. + hash(floor(mote) + 3.) * TAU)) * smoothstep(13., 4., reach);
	let plankton = mix(vec3f(0., .10, .50), vec3f(.10, .95, .92), clamp(s.b * 1.1, 0., 1.)) * glow * (.10 + 4.6 * grain * grain * grain + .5 * grain) * 1.9 + vec3f(.55, 1., .95) * speck * glow * 4.;
	let below = vec3f(.0008, .011, .018) + jellyfish(vec3f(p.x, 0., p.y), refract(d, normalize(vec3f(-slope.x * .35, 1., -slope.y * .35)), 1. / 1.33)) + plankton;
	let twin = boat(vec3f(p.x, 0., p.y), r, 1e3);
	var c = mix(below, sky(r, .012 + sqrt(sea.z) * .30) * (1. - twin.a) + twin.rgb * 1.6 + fireflies(vec3f(p.x, 0., p.y), r, 60.) * .8, clamp(fresnel, 0., 1.));
	c += vec3f(.80, .90, 1.) * path * (.25 + fresnel);
	c = c * (1. - skiff.a) + skiff.rgb;
	return (c + fireflies(EYE, d, reach)) * 1.35;
}

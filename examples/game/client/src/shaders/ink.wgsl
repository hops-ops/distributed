// A brush painting that keeps moving. Peaks are strokes: dark and wet at the
// top edge, dry and broken below, lost in mist. `state` is wet ink you drop,
// which creeps outward unevenly through the paper.
const PAPER = vec3f(1.02, .82, .56);
const INK = vec3f(.012, .013, .020);

fn fiber(p: vec2f) -> f32 { return noise(p * vec2f(90., 14.)) * .5 + noise(p * vec2f(16., 120.)) * .5; }
@fragment fn step_state(@builtin(position) at: vec4f) -> @location(0) vec4f {
	let n = vec2f(textureDimensions(state));
	let uv = at.xy / n;
	let e = 1. / n;
	let here = textureSampleLevel(state, smooth_repeat, uv, 0.).rg;
	// Uneven paper lets ink run further in some directions than others.
	let pull = (vec2f(noise(uv * vec2f(92., 46.)), noise(uv * vec2f(92., 46.) + 9.)) - .5) * .22 * e;
	var sum = vec2f(0.);
	for (var i = 0; i < 4; i++) {
		let a = f32(i) * TAU / 4. + .4;
		sum += textureSampleLevel(state, smooth_repeat, uv + pull + vec2f(cos(a), sin(a)) * e * 1.4, 0.).rg;
	}
	let absorb = .012 + .05 * smoothstep(.3, .7, noise(uv * vec2f(140., 70.)));
	var ink = mix(here, sum * .25, vec2f(absorb, absorb * 2.6)) * vec2f(.99985, .9994);
	let gap = (uv - u.pointer * vec2f(.25, .5) - .5) * vec2f(4., 2.);
	let bristle = .35 + .9 * noise(vec2f(atan2(gap.y, gap.x) * 9., 3.)) * noise(uv * vec2f(420., 210.));
	let load = smoothstep(.066, .030, length(gap));
	ink = max(ink, u.press * vec2f(load * bristle * 1.35, load * .9));
	return vec4f(clamp(ink, vec2f(0.), vec2f(1.2)), 0., 1.);
}

// Limestone towers: height of the skyline, and where along a tower we are.
fn towers(x: f32, layer: f32) -> vec2f {
	var top = 0.;
	var across = 0.;
	let q = x * (1.9 - layer * .12) + layer * 7.3;
	for (var j = -1; j < 2; j++) {
		let id = floor(q) + f32(j);
		let key = vec2f(id, layer);
		let at = (q - id - .5 - (hash(key + 3.) - .5) * .5) / (.36 + .36 * hash(key));
		// Peaks stand in groups with open water between them.
		let group = smoothstep(.30, .70, noise(vec2f(id * .47, layer * 5. + 2.)));
		let tall = (.10 + .95 * group) * (.45 + .55 * hash(key + 9.));
		let shape = tall * pow(max(1. - pow(abs(at + .12 * sin(at * 5. + id * 2.)), 2.3), 0.), .72);
		if (shape > top) { top = shape; across = at; }
	}
	return vec2f(top + (fbm(vec2f(x * 8., layer * 3.), 5) - .47) * (.05 + .16 * top), across);
}
fn bird(p: vec2f, flap: f32) -> f32 {
	let wing = abs(p.x);
	let y = wing * (.55 + .5 * flap) - wing * wing * 9.;
	return smoothstep(.0045, .001, abs(p.y - y)) * smoothstep(.052, .040, wing);
}
// One stroke from a to b that swells, thins and dries out.
fn stroke(p: vec2f, a: vec2f, b: vec2f, wide: f32, dry: f32) -> f32 {
	let ab = b - a;
	let s = clamp(dot(p - a, ab) / dot(ab, ab), 0., 1.);
	let off = p - a - ab * s;
	let side = dot(off, normalize(vec2f(-ab.y, ab.x)));
	let edge = wide * (.65 + .5 * sin(s * 3.1)) * (1. + .35 * (noise(vec2f(s * 14., wide * 900.)) - .5));
	let hairs = noise(vec2f(side / wide * 5., s * 5. + wide * 700.));
	return smoothstep(edge, edge * .72, length(off)) * mix(1., smoothstep(.25, .6, hairs), dry * s);
}
fn leaf(p: vec2f, at: vec2f, angle: f32, size: f32) -> f32 {
	let q = turn(-angle) * (p - at) / size;
	let wide = .115 * pow(max(q.x, 0.), .55) * (1. - q.x) * 1.9;
	return smoothstep(.012, -.012, abs(q.y + .10 * q.x * q.x) - wide) * step(0., q.x) * step(q.x, 1.) * (.72 + .28 * noise(q * vec2f(3., 60.)));
}
fn bamboo(uv: vec2f, sway: f32) -> f32 {
	var ink = 0.;
	for (var i = 0; i < 3; i++) {
		let k = f32(i);
		let x0 = -1.64 + k * .125 + .04 * sin(k * 5.);
		let y = uv.y + 1.05;
		let x = uv.x - x0 - (.030 + .018 * k + sway * .5) * y * y;
		let r = .021 - .005 * k;
		let joint = abs(fract(y * 2.3 + k * .37) - .5) / 2.3;
		let node = smoothstep(.013, .006, joint);
		let shade = .40 + .60 * smoothstep(-r, r, x) + .25 * noise(vec2f(x * 400., y * 5.));
		ink = max(ink, smoothstep(r, r * .82, abs(x) - node * .004) * (1. - smoothstep(.007, .003, joint)) * clamp(shade * (1. - .20 * k), 0., 1.));
		for (var j = 0; j < 9; j++) {
			let key = vec2f(f32(j), k * 7.);
			let up = .75 + f32(j) * .155 + .07 * hash(key);
			let root = vec2f(x0 + (.030 + .018 * k + sway * .5) * up * up, up - 1.05);
			let side = select(-1., 1., hash(key + 2.) > .32);
			let stem = root + vec2f(side * .10, .035);
			ink = max(ink, stroke(uv, root, stem, .0035, .3) * .8);
			for (var m = 0; m < 4; m++) {
				let way = -.25 - f32(m) * .42 + (hash(key + f32(m)) - .5) * .4 + sway * 2.;
				let angle = select(3.1416 - way, way, side > 0.);
				ink = max(ink, leaf(uv, stem, angle, .15 + .10 * hash(key + f32(m) + 5.)) * (.96 - .16 * k));
			}
		}
	}
	return ink;
}
fn boat(p: vec2f) -> f32 {
	let hull = smoothstep(.004, -.002, abs(p.y - .10 * p.x * p.x * 9. * .5 + .006) - .011 * (1. - pow(abs(p.x) / .125, 2.))) * step(abs(p.x), .125);
	let roof = smoothstep(.003, -.001, abs(length((p - vec2f(.018, .004)) * vec2f(1., 1.5)) - .040) - .006) * step(.004, p.y);
	let man = stroke(p, vec2f(-.062, .008), vec2f(-.058, .048), .0075, 0.) + smoothstep(.004, .0, abs(p.y - .058 + abs(p.x + .057) * .55) - .003) * step(abs(p.x + .057), .020);
	let pole = stroke(p, vec2f(-.048, .040), vec2f(-.150, .098), .0018, 0.) + stroke(p, vec2f(-.150, .098), vec2f(-.153, -.02), .0007, 0.) * .6;
	return clamp(hull + roof + man + pole, 0., 1.);
}
fn painting(uv: vec2f) -> vec2f { // ink amount, red amount
	let drift = u.time * .008 - u.look.x * .6;
	var ink = 0.;
	let sun = length(uv - vec2f(.42 - u.look.x * .1, .62)) + (fbm(uv * 9., 3) - .5) * .014;
	var red = smoothstep(.142, .134, sun) * (.80 + .3 * fbm(uv * 30., 3));
	let shore = -.40;
	for (var i = 0; i < 5; i++) {
		let k = f32(i);
		let depth = k / 4.;
		let x = uv.x + drift * (1. + k * 1.3) + k * .9;
		let t = towers(x, k);
		let base = -.05 - k * .080;
		let top = base + t.x * select(.98 - k * .115, .74, i == 0);
		let below = top - uv.y;
		if (below < -.004 || uv.y < shore - .01) { continue; }
		let tone = mix(.20, 1.35, pow(depth, 1.3));
		// Pressure on the outline comes and goes.
		let press = smoothstep(.25, .75, noise(vec2f(x * 6., k * 9.)));
		let edge = exp(-max(below, 0.) * mix(75., 40., press)) * (.35 + .75 * press);
		// Strokes run down the rock, following its sides.
		let fall = vec2f(t.y * 7. + x * 5. + (noise(vec2f(x * 14., uv.y * 9.)) - .5) * 1.2, uv.y * 5.5);
		let hatch = smoothstep(.46, .70, fbm(fall * vec2f(3.4, 1.), 4)) * smoothstep(.0, .06, below);
		let shade = smoothstep(-.4, .9, t.y);
		let mist = smoothstep(.02, .24 + .10 * depth, uv.y - base + .10 * fbm(vec2f(x * 2. - u.time * .02, k), 3));
		// Loaded brush at the summit, water below: the wash thins as it falls.
		let wash = exp(-max(below, 0.) * mix(3.2, 4.6, depth)) * (.55 + .45 * shade) * (.75 + .5 * fbm(vec2f(x * 5., uv.y * 4. + k), 4));
		let body = tone * (edge * .55 + wash * .95 + hatch * (.16 + .42 * shade)) * mist;
		// Scrub on the ledges, dabbed on.
		let dab = smoothstep(.56, .70, noise(vec2f(x * 60., uv.y * 72.)) * .6 + noise(vec2f(x * 21., uv.y * 25.)) * .5) * smoothstep(.10, .0, below) * mist * tone;
		let cover = smoothstep(-.004, .004, below);
		ink = mix(ink, clamp(max(body, dab * .9), 0., 1.), cover);
		red *= 1. - cover;
	}
	// The river: mostly bare paper, a few long horizontal pulls of the brush.
	if (uv.y < shore + .10) {
		let q = vec2f(uv.x * 1.6 + drift * 3. + sin(uv.y * 30. + u.time * .4) * .02, uv.y * 34.);
		let calm = smoothstep(.62, .80, noise(q * vec2f(1., 1.)) * .7 + noise(q * vec2f(3.1, 2.3) + 9.) * .4);
		ink = max(ink, calm * .34 * smoothstep(shore + .10, shore - .10, uv.y) * smoothstep(-1.1, -.6, uv.y));
	}
	let place = vec2f(.62 + sin(u.time * .10) * .05 - u.look.x * 1.2, -.545 + sin(u.time * .8) * .003);
	ink = max(ink, boat((uv - place) / 1.35) * .96);
	let under = vec2f(uv.x + sin(uv.y * 90. + u.time * 1.6) * .006, 2. * place.y - uv.y - .02);
	ink = max(ink, boat((under - place) / 1.35) * .30);
	for (var i = 0; i < 7; i++) {
		let k = f32(i);
		let side = select(-1., 1., (i & 1) == 0);
		let row = ceil(k * .5);
		let lead = vec2f(-.55 + (u.time * .035 + .35) % 2.6, .66 + sin(u.time * .25) * .03);
		let at = lead + vec2f(-row * .080, side * row * .038) + vec2f(0., sin(u.time * 1.3 + k) * .006);
		ink = max(ink, bird((uv - at) * (1.15 + k * .05), sin(u.time * 5. + k * 1.3)) * .9);
	}
	ink = max(ink, bamboo(uv, sin(u.time * .5) * .006 + sin(u.time * 1.3) * .002));
	// The bank the bamboo grows from: one broad wet pull, and grass.
	let bank = -.80 - .30 * smoothstep(-1.75, -.55, uv.x) + .06 * fbm(vec2f(uv.x * 5., 2.), 4);
	let soil = smoothstep(.03, -.05, uv.y - bank) * (.50 + .5 * fbm(uv * vec2f(4., 26.), 4));
	var tuft = 0.;
	if (uv.x < -.6 && uv.y > bank - .05 && uv.y < bank + .3) {
		for (var i = -3; i < 4; i++) {
			let id = floor(uv.x * 30.) + f32(i);
			let root = vec2f((id + hash(vec2f(id, 1.))) / 30., bank - .03);
			let tall = .05 + .20 * pow(hash(vec2f(id, 2.)), 2.);
			let lean = (hash(vec2f(id, 3.)) - .35) * .5 + sin(u.time * .7 + id * .4) * .04;
			let up = clamp((uv.y - root.y) / tall, 0., 1.);
			let off = abs(uv.x - root.x - lean * tall * up * up);
			tuft = max(tuft, smoothstep(.0045 * (1. - up) + .0012, .0005, off) * step(uv.y, root.y + tall) * (.45 + .55 * hash(vec2f(id, 4.))));
		}
	}
	ink = max(ink, max(soil * .95 * smoothstep(-.35, -.85, uv.x), tuft * .9 * smoothstep(-.6, -.8, uv.x)));
	// The painter's seal.
	let q = (uv - vec2f(1.56, -.74)) / .060;
	let square = max(abs(q.x), abs(q.y)) + (noise(uv * 90.) - .5) * .12;
	let cut = floor((q + 1.) * 3.5);
	let carved = step(.5, hash(cut + 4.)) * step(max(abs(q.x), abs(q.y)), .80);
	red = max(red, smoothstep(1., .92, square) * (1. - carved * .92) * (.82 + .3 * noise(uv * 70.)));
	return vec2f(ink, red);
}
fn image(uv: vec2f) -> vec3f {
	// The hand is never steady: the whole drawing is resampled a little off.
	let boil = floor(u.time * 5.);
	let wobble = (vec2f(noise(uv * 11. + boil), noise(uv * 11. + boil + 40.)) - .5) * .0030;
	let p = painting(uv + wobble);
	let grain = fiber(uv);
	var ink = clamp(p.x * (.84 + .34 * grain), 0., 1.);
	let wet = textureSampleLevel(state, smooth_repeat, uv * vec2f(.25, .5) + .5, 0.).rg;
	let ring = smoothstep(.03, .16, wet.g) * smoothstep(.42, .16, wet.g) * .20; // pigment gathers at the drying edge
	let blot = smoothstep(.05, .60, wet.r + (fbm(uv * vec2f(60., 90.), 3) - .45) * .30);
	ink = max(ink, clamp(blot * (.80 + .25 * grain) + ring + wet.g * .16, 0., 1.));
	let age = fbm(uv * 1.7 + 3., 4);
	var c = PAPER * (.90 + .12 * grain) * (.90 + .20 * age) * (1. - .16 * dot(uv * vec2f(.5, .8), uv * vec2f(.5, .8)));
	c = mix(c, vec3f(.60, .040, .020), p.y * .90 * (.85 + .2 * grain));
	// Thin ink is cool grey, thick ink nearly black.
	return mix(c, mix(vec3f(.30, .31, .34), INK, ink), pow(ink, .85));
}

// Shared by every scene. A scene defines `image` (color of a pixel) and may
// define `step`, a simulation pass that rewrites the `state` texture.
struct Frame {
	size: vec2f,
	time: f32,
	index: f32,
	pointer: vec2f, // same units as `uv` below
	look: vec2f,    // yaw, pitch
	press: f32,
}
@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var state: texture_2d<f32>;
@group(0) @binding(2) var smooth_repeat: sampler;

const TAU = 6.2831853;

@vertex fn cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
	return vec4f(f32(i & 1u) * 4. - 1., f32(i >> 1u) * 4. - 1., 0., 1.);
}
// Linear light. `post.wgsl` adds bloom, smooths edges and maps it to the screen.
@fragment fn paint(@builtin(position) at: vec4f) -> @location(0) vec4f {
	let uv = vec2f(at.x * 2. - u.size.x, u.size.y - at.y * 2.) / u.size.y;
	return vec4f(clamp(image(uv), vec3f(0.), vec3f(60.)), 1.);
}

fn hash(p: vec2f) -> f32 {
	var q = fract(vec3f(p.xyx) * .1031);
	q += dot(q, q.yzx + 33.33);
	return fract((q.x + q.y) * q.z);
}
fn hash3(p: vec3f) -> f32 {
	var q = fract(p * .1031);
	q += dot(q, q.zyx + 31.32);
	return fract((q.x + q.y) * q.z);
}
fn noise(p: vec2f) -> f32 {
	let i = floor(p);
	let f = fract(p);
	let w = f * f * (3. - 2. * f);
	return mix(mix(hash(i), hash(i + vec2f(1., 0.)), w.x), mix(hash(i + vec2f(0., 1.)), hash(i + 1.), w.x), w.y);
}
fn noise3(p: vec3f) -> f32 {
	let i = floor(p);
	let f = fract(p);
	let w = f * f * (3. - 2. * f);
	let e = vec2f(0., 1.);
	return mix(
		mix(mix(hash3(i), hash3(i + e.yxx), w.x), mix(hash3(i + e.xyx), hash3(i + e.yyx), w.x), w.y),
		mix(mix(hash3(i + e.xxy), hash3(i + e.yxy), w.x), mix(hash3(i + e.xyy), hash3(i + e.yyy), w.x), w.y), w.z);
}
fn fbm(p: vec2f, octaves: i32) -> f32 {
	var q = p;
	var sum = 0.;
	var amp = .5;
	for (var i = 0; i < octaves; i++) {
		sum += amp * noise(q);
		q = mat2x2f(1.6, 1.2, -1.2, 1.6) * q + 17.3;
		amp *= .5;
	}
	return sum;
}
// Noise and its slope.
fn noised(p: vec2f) -> vec3f {
	let i = floor(p);
	let f = fract(p);
	let w = f * f * f * (f * (f * 6. - 15.) + 10.);
	let dw = 30. * f * f * (f * (f - 2.) + 1.);
	let a = hash(i);
	let b = hash(i + vec2f(1., 0.)) - a;
	let c = hash(i + vec2f(0., 1.)) - a;
	let k = hash(i + 1.) - a - b - c;
	return vec3f(a + b * w.x + c * w.y + k * w.x * w.y, dw * (vec2f(b, c) + k * w.yx));
}
// Height that gathers detail on ridges and stays smooth on steep slopes, as
// if water had run down it.
fn eroded(p: vec2f, octaves: i32) -> f32 {
	var q = p;
	var sum = 0.;
	var amp = .5;
	var slope = vec2f(0.);
	for (var i = 0; i < octaves; i++) {
		let n = noised(q);
		slope += n.yz;
		sum += amp * n.x / (1. + dot(slope, slope));
		q = mat2x2f(1.6, 1.2, -1.2, 1.6) * q + 17.3;
		amp *= .5;
	}
	return sum;
}
fn fbm3(p: vec3f, octaves: i32) -> f32 {
	var q = p;
	var sum = 0.;
	var amp = .5;
	for (var i = 0; i < octaves; i++) {
		sum += amp * noise3(q);
		q = q.yzx * 2.03 + 11.7;
		amp *= .5;
	}
	return sum;
}
// Distance to the nearest cell center, to the cell border, and a cell id.
fn cells(p: vec2f) -> vec3f {
	let i = floor(p);
	var first = 9.;
	var second = 9.;
	var id = 0.;
	for (var y = -1; y < 2; y++) {
		for (var x = -1; x < 2; x++) {
			let c = i + vec2f(f32(x), f32(y));
			let d = length(p - c - .15 - .7 * vec2f(hash(c), hash(c + 37.)));
			if (d < first) { second = first; first = d; id = hash(c + 71.); } else { second = min(second, d); }
		}
	}
	return vec3f(first, second - first, id);
}
fn turn(a: f32) -> mat2x2f { return mat2x2f(cos(a), sin(a), -sin(a), cos(a)); }

// Looking along +z, y up.
fn ray(uv: vec2f, yaw: f32, pitch: f32, zoom: f32) -> vec3f {
	var d = normalize(vec3f(uv, zoom));
	let yz = turn(pitch) * vec2f(d.z, d.y);
	d = vec3f(d.x, yz.y, yz.x);
	let xz = turn(-yaw) * d.xz;
	return vec3f(xz.x, d.y, xz.y);
}
fn stars(d: vec3f) -> vec3f {
	var sum = vec3f(0.);
	for (var layer = 0; layer < 2; layer++) {
		let p = d * (70. + 80. * f32(layer));
		let cell = floor(p);
		let h = hash3(cell + f32(layer) * 91.);
		let spot = vec3f(.3) + .4 * vec3f(hash3(cell + 5.), hash3(cell + 9.), hash3(cell + 13.));
		let gap = length(fract(p) - spot);
		let tint = mix(vec3f(1., .72, .5), vec3f(.62, .78, 1.), hash3(cell + 21.));
		sum += tint * step(.93, h) * smoothstep(.16, 0., gap) * (.5 + 5. * pow(hash3(cell + 3.), 6.));
	}
	return sum;
}

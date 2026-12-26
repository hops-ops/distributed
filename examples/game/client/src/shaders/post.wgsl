// Runs after every scene, with the scene's picture and its smaller copies
// bound as `state`.
fn sample_at(p: vec2f, level: f32) -> vec3f {
	let half_ = .5 / vec2f(textureDimensions(state, i32(level)));
	return textureSampleLevel(state, smooth_repeat, clamp(p, half_, 1. - half_), level).rgb;
}
fn luma(c: vec3f) -> f32 { return dot(c, vec3f(.299, .587, .114)); }

// Half size. Weighting by brightness keeps one hot pixel from flickering.
@fragment fn halve(@builtin(position) at: vec4f) -> @location(0) vec4f {
	let texel = 1. / vec2f(textureDimensions(state));
	var sum = vec4f(0.);
	for (var i = 0; i < 4; i++) {
		let c = sample_at((at.xy * 2. + vec2f(f32(i & 1), f32(i >> 1u)) * 2. - 1.) * texel, 0.);
		sum += vec4f(c, 1.) / (1. + luma(c) * .25);
	}
	return vec4f(sum.rgb / sum.a, 1.);
}
fn film(c: vec3f) -> vec3f {
	let mapped = c * (2.51 * c + .03) / (c * (2.43 * c + .59) + .14);
	return pow(clamp(mapped, vec3f(0.), vec3f(1.)), vec3f(1. / 2.2));
}
@fragment fn finish(@builtin(position) at: vec4f) -> @location(0) vec4f {
	let texel = 1. / u.size;
	let p = at.xy * texel;
	var bloom = vec3f(0.);
	for (var level = 1; level < i32(textureNumLevels(state)); level++) {
		let e = 1. / vec2f(textureDimensions(state, level));
		for (var i = 0; i < 4; i++) {
			bloom += sample_at(p + (vec2f(f32(i & 1), f32(i >> 1u)) - .5) * e, f32(level)) * .25;
		}
	}
	bloom *= .11 / f32(textureNumLevels(state) - 1u);
	// Edges: blend along the direction where brightness changes least.
	let here = film(sample_at(p, 0.) * .89 + bloom);
	let nw = luma(film(sample_at(p + vec2f(-.5, -.5) * texel, 0.) * .89 + bloom));
	let ne = luma(film(sample_at(p + vec2f(.5, -.5) * texel, 0.) * .89 + bloom));
	let sw = luma(film(sample_at(p + vec2f(-.5, .5) * texel, 0.) * .89 + bloom));
	let se = luma(film(sample_at(p + vec2f(.5, .5) * texel, 0.) * .89 + bloom));
	var along = vec2f(sw + se - nw - ne, nw + sw - ne - se);
	let soft = max((nw + ne + sw + se) * .03125, .0078);
	along = clamp(along / (min(abs(along.x), abs(along.y)) + soft), vec2f(-8.), vec2f(8.)) * texel;
	let near = .5 * (film(sample_at(p + along * (1. / 3. - .5), 0.) * .89 + bloom) + film(sample_at(p + along * (2. / 3. - .5), 0.) * .89 + bloom));
	let far = near * .5 + .25 * (film(sample_at(p - along * .5, 0.) * .89 + bloom) + film(sample_at(p + along * .5, 0.) * .89 + bloom));
	let low = min(luma(here), min(min(nw, ne), min(sw, se)));
	let high = max(luma(here), max(max(nw, ne), max(sw, se)));
	let outside = luma(far) < low || luma(far) > high;
	let grain = (hash(at.xy + fract(u.time) * 61.) - .5) / 160.;
	return vec4f(select(far, near, outside) + grain, 1.);
}

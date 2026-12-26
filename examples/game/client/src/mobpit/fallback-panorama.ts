export const panorama = /* glsl */ `
// The same distant environment feeds the sky dome and specular water.
// Axes are Babylon's x, up, north. Only sample the ridge at low angles.
uniform sampler2D airLut;
uniform sampler2D cloudMap;
uniform sampler2D ridgeMap;
uniform vec4 solar;    // direction, daylight
uniform vec4 lunar;    // direction, night
uniform vec4 weather;  // cover, rain, fog, snow
uniform vec4 haze;     // horizon colour, sunset
uniform float drift;

vec3 skyRadiance(vec3 ray) {
	float az = dot(ray.xz, solar.xz) / max(0.00001, length(ray.xz) * length(solar.xz));
	float slice = 15.0 * sqrt(0.5 - 0.5 * clamp(az, -1.0, 1.0));
	vec2 p = vec2(39.0 * sqrt(max(0.0, ray.y)), clamp(12.0 + 32.0 * sign(solar.y) * sqrt(abs(solar.y)), 0., 44.));
	p += 0.5;
	p.y += 45.0 * min(14.0, floor(slice));
	vec3 lo = texture2D(airLut, p / vec2(40., 720.)).rgb;
	vec3 hi = texture2D(airLut, (p + vec2(0., 45.)) / vec2(40., 720.)).rgb;
	return mix(lo, hi, min(1., slice - min(14., floor(slice))));
}

vec3 distantLand(vec3 ray, vec3 sky) {
	float horizontal = max(0.0001, length(ray.xz));
	float slope = ray.y / horizontal;
	if (slope <= 0. || slope >= 0.32) return sky;
	vec2 dir = ray.xz / horizontal;
	vec2 uv = vec2(atan(dir.x, dir.y) * 0.159154943 + 0.5, slope / 0.32);
	// The range channel is a distance, not alpha. Filter coverage
	// separately to keep empty sky texels from darkening the skyline.
	vec2 size = vec2(2048., 144.);
	vec2 grid = uv * size - 0.5;
	vec2 xy = (floor(grid) + 0.5) / size;
	vec2 f = fract(grid);
	vec4 a = texture2D(ridgeMap, xy);
	vec4 b = texture2D(ridgeMap, xy + vec2(1., 0.) / size);
	vec4 c = texture2D(ridgeMap, xy + vec2(0., 1.) / size);
	vec4 d = texture2D(ridgeMap, xy + 1. / size);
	vec4 weight = vec4(1. - f.x, f.x, 1. - f.x, f.x) * vec4(1. - f.y, 1. - f.y, f.y, f.y);
	float coverage = dot(weight, step(vec4(0.01), vec4(a.w, b.w, c.w, d.w)));
	if (coverage < 0.001) return sky;
	vec4 ridge = mix(mix(a, b, f.x), mix(c, d, f.x), f.y) / coverage;
	float up = ridge.g;
	float tangent = ridge.r * 2. - 1.;
	vec2 face = vec2(dir.y, -dir.x) * tangent - dir * sqrt(max(0., 1. - tangent*tangent - up*up));
	vec3 normal = normalize(vec3(face.x, up, face.y));
	float sun = max(0., dot(normal, solar.xyz));
	float altitude = slope * 1.3125 * ridge.a + 0.076 * (ridge.b - 0.5) + 0.052 * (up - 0.65);
	float ice = smoothstep(0.143, 0.19, altitude + weather.w * 0.11) * smoothstep(0.38, 0.78, up);
	vec3 stone = mix(vec3(0.035, 0.15, 0.17), vec3(0.23, 0.25, 0.32), smoothstep(0.03, 0.12, altitude));
	vec3 colour = mix(stone, vec3(0.63, 0.72, 0.91), ice);
	vec3 beam = mix(vec3(1., 0.93, 0.81), vec3(1., 0.48, 0.23), haze.a);
	colour *= vec3(0.62, 0.74, 1.) * (0.46 + up * 0.4) + beam * sun * (1.25 - weather.x);
	colour = mix(colour, colour * 0.16 + vec3(0.012, 0.018, 0.045), lunar.w);
	float mist = clamp(0.08 + 0.50 * ridge.a + dot(weather.xyz, vec3(0.19, 0.24, 0.46)), 0., 1.);
	colour = mix(haze.rgb, colour, (1. - mist) * (0.32 + 0.68 * smoothstep(0., 0.14, slope)));
	return mix(sky, colour, coverage * smoothstep(0., 0.033, slope));
}

vec3 panorama(vec3 ray) {
	float light = max(0., dot(solar.xyz, ray));
	float moon = max(0., dot(lunar.xyz, ray));
	vec3 warm = mix(vec3(1., 0.91, 0.78), vec3(1., 0.47, 0.21), haze.a);
	vec3 clear = skyRadiance(ray) * vec3(0.97, 1.025, 1.1) + vec3(0.05, 0.12, 0.17) * solar.w * (1. - haze.a);
	clear += warm * solar.w * (0.24 * pow(light, 14.) + 0.53 * pow(light, 138.) + 1.6 * smoothstep(0.99944, 0.99971, light));
	vec3 night = vec3(0.015, 0.035, 0.087) + vec3(0.06, 0.11, 0.13) * (1. - ray.y);
	night += vec3(0.71, 0.83, 1.) * (0.25 * pow(moon, 105.) + smoothstep(0.99948, 0.99962, moon));
	clear = mix(clear, night, lunar.w);
	vec2 p = ray.xz * vec2(0.084, 0.125) / (0.12 + max(0., ray.y)) + vec2(drift, drift * 0.5);
	vec2 mass = texture2D(cloudMap, p).rg;
	float billow = texture2D(cloudMap, p * 3. + vec2(drift, 0.)).g;
	float veil = mass.r * 0.62 + mass.g * 0.19 + billow * 0.19;
	float threshold = 0.73 - 0.57 * weather.x;
	float cover = smoothstep(threshold - 0.11, threshold + 0.105, veil);
	vec3 shade = mix(vec3(0.34, 0.45, 0.61), vec3(0.49, 0.29, 0.37), haze.a);
	vec3 cloud = mix(shade, warm, clamp(0.51 + 0.64 * (billow - mass.r) + pow(light, 16.) * 0.5, 0., 1.));
	cloud *= 1. - weather.y * 0.56;
	cloud = mix(cloud, vec3(0.042, 0.077, 0.144) + 0.088 * billow, lunar.w);
	vec3 sky = mix(clear, cloud, cover);
	float horizonBlend = smoothstep(-0.005, 0.135, ray.y) * (1. - weather.z * 0.65);
	return distantLand(ray, mix(haze.rgb, sky, horizonBlend));
}
`;

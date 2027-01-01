// Temporal color reconstruction. Variance clipping, luminance weighting and
// the moving reconstruction kernel follow Three.js r187 TRAA/TAAU and
// three-rs-wasm e66d38c. See the MIT notice at the end of this file.
//
// Prefix of CameraMotion shared by reconstruction and the presentation lens.
struct ResolveView {
    current_from_previous: mat4x4f,
    // UV offsets to the jittered depth buffers, current then previous.
    depth_offset: vec4f,
    // Shutter fraction, focal distance, aperture at 1080p, output scale.
    lens: vec4f,
    inverse_clip: vec4f,
}
@group(0) @binding(0) var<uniform> view: ResolveView;
@group(0) @binding(1) var color: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var motion: texture_2d<f32>;
@group(0) @binding(4) var history: texture_2d<f32>;
@group(0) @binding(5) var previous_depth: texture_depth_2d;
@group(0) @binding(6) var linear_sampler: sampler;

@vertex fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2. - 1., 0., 1.);
}

fn bound_history(old: vec4f, mean: vec4f, extent: vec3f) -> vec4f {
    let delta = old - mean;
    let distance = abs(delta.rgb) / (extent + vec3f(1e-7));
    let scale = max(1., max(distance.r, max(distance.g, distance.b)));
    return mean + delta / scale;
}

fn luminance(c: vec3f) -> f32 {
    return dot(c, vec3f(.2126, .7152, .0722));
}

fn response(c: vec3f) -> f32 {
    return 1. / (1. + luminance(c) / (1. + max(c.r, max(c.g, c.b))));
}

@fragment fn resolve(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(color));
    let last = vec2i(size) - 1;
    let uv = pixel.xy / vec2f(textureDimensions(history));
    let pos = uv * size;
    let jitter = -view.depth_offset.xy * size;
    let center = clamp(vec2i(floor(pos - jitter)), vec2i(0), last);

    // Use the nearest velocity at an edge. An explicit rejection at this
    // pixel (reveal, cut, edit) must survive the foreground search.
    var nearest = center;
    var front = 2.;
    var back = -1.;
    for (var x = -1; x <= 1; x++) {
        for (var y = -1; y <= 1; y++) {
            let tap = clamp(center + vec2i(x, y), vec2i(0), last);
            let z = textureLoad(depth, tap, 0);
            if z < front { front = z; nearest = tap; }
            back = max(z, back);
        }
    }
    let surface = textureLoad(motion, center, 0);
    let closest = textureLoad(motion, nearest, 0);
    let confidence = min(surface.z, closest.z);
    let shift = closest.xy * vec2f(.5, -.5);
    let old_uv = uv - shift;
    let previous = clamp(vec2i((old_uv + view.depth_offset.zw) * size), vec2i(0), last);
    let old_z = textureLoad(previous_depth, previous, 0);
    let clip = view.current_from_previous * vec4f((old_uv - .5) * vec2f(2., -2.), old_z, 1.);
    let separation = front - clip.z / clip.w;
    let inside = all(old_uv >= vec2f(0.)) && all(old_uv <= vec2f(1.));
    let valid = confidence >= .5 && inside && clip.w > 0. &&
                (back - front > .001 || separation <= .0005);

    // Widen the allowed neighborhood only where history is reliable and
    // nearly stationary. Avoid averaging thin static blades into their
    // surroundings, without weakening the faster moving-edge constraint.
    let travel = length(shift * size);
    let speed = clamp(travel / 128., 0., 1.);
    let supported = select(0., smoothstep(.62, .99, confidence), valid);
    let moving = smoothstep(.025, .32, travel);
    let calm = supported * (1. - moving);

    // Jitter puts each source sample off the output ray. Reconstruct it
    // with positive weights before mixing with history. During motion,
    // filtering the history over and over softens thin features. Trust
    // the present a little more while reprojection is well supported.
    let current = supported * moving;
    let sharpness = select(mix(5., 15., calm),
                           mix(mix(2.29, 3.6, calm), 4.75, current), UPSCALE);
    var first = vec4f(0.);
    var second = vec4f(0.);
    var sample_color = vec4f(0.);
    var total = 0.;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let tap = center + vec2i(x, y);
            let c = max(textureLoad(color, clamp(tap, vec2i(0), last), 0), vec4f(0.));
            first += c;
            second += c * c;
            let d = pos - (vec2f(tap) + .5 + jitter);
            let w = exp(-dot(d, d) * sharpness);
            sample_color += w * c;
            total += w;
        }
    }
    sample_color /= max(total, .00001);
    if !valid { return sample_color; }

    let mean = first / 9.;
    let sigma = sqrt(max(second.rgb / 9. - mean.rgb * mean.rgb, vec3f(0.)));
    let width = mix(.5, 1., (1. - speed) * (1. - speed)) * (1. + .5 * calm);
    let old = textureSampleLevel(history, linear_sampler, old_uv, 0.);
    var retained = bound_history(old, mean, sigma * width);
    var amount = .025 + speed + .20 * current;
    if UPSCALE {
        // Preserve subpixel structure when the two depth samples agree.
        let average = luminance(mean.rgb);
        let edge = abs(luminance(sample_color.rgb) - average) / max(.00001, average);
        if abs(separation) <= .0005 {
            retained = mix(retained, old, smoothstep(0., .2, edge));
        }
    } else {
        let phase = fract(shift * size);
        let footprint = max(phase, 1. - phase);
        amount = .05 + speed + (1. - footprint.x * footprint.y) / 2.;
    }
    // Newly exposed ground contains few samples. Rebuild it faster than
    // a settled surface until the previous-coverage mask has decayed.
    amount = clamp(amount, .32 * min(1., 2. * (1. - confidence)), 1.);
    let a = amount * response(sample_color.rgb);
    let b = (1. - amount) * response(retained.rgb);
    return (a * sample_color + b * retained) / (a + b);
}

// The lens reads the clean result through the history binding. Its output
// is presented once, so neither the aperture nor the shutter can feed back.
fn inverse_distance(p: vec2i) -> f32 {
    return mix(view.inverse_clip.x, view.inverse_clip.y, textureLoad(depth, p, 0));
}

@fragment fn photograph(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(history));
    let scene = vec2f(textureDimensions(depth));
    let last = vec2i(scene) - 1;
    let uv = pixel.xy / size;
    let sample_uv = uv + view.depth_offset.xy;
    let p = clamp(vec2i(sample_uv * scene), vec2i(0), last);
    let center = textureLoad(history, vec2i(pixel.xy), 0);
    let velocity = textureLoad(motion, p, 0);
    // Unjittered NDC displacement, with hard rejections at cuts and reveals.
    let trail = velocity.xy * vec2f(.5, -.5) * size * view.lens.x;
    let travel = length(trail);
    let scale = view.lens.w;
    let shutter = select(vec2f(0.), trail * min(1., 6. * scale / max(travel, .001)),
                         velocity.z >= .5 && travel > .8);
    if view.lens.z == 0. && dot(shutter, shutter) < .64 { return center; }
    let z = inverse_distance(p);
    // The focal band covers both speakers and the subject's face and hands.
    let defocus = abs(1. - z * view.lens.y);
    let radius = view.lens.z * scale * clamp((defocus - .16) / .84, 0., 1.);
    if radius < .5 && dot(shutter, shutter) < .64 { return center; }
    var total = center.rgb;
    var weight = 1.;
    // Stratify the exposure along the velocity. The disc adds a second
    // dimension only during portraits. Reject unrelated depth layers.
    const disc = array<vec2f, 8>(
        vec2f(.19, .11), vec2f(-.39, .25), vec2f(.13, -.53), vec2f(.31, .62),
        vec2f(-.71, -.29), vec2f(.82, -.21), vec2f(-.48, .79), vec2f(-.19, -.95));
    for (var i = 0; i < 8; i++) {
        let delta = (disc[i] * radius + (f32(i) / 7. - .5) * shutter) / size;
        let q = clamp(vec2i((sample_uv + delta) * scene), vec2i(0), last);
        let tap = inverse_distance(q);
        let difference = abs(tap - z) / max(max(tap, z), .02);
        let w = 1. - smoothstep(.06, .18, difference);
        total += textureSampleLevel(history, linear_sampler, uv + delta, 0.).rgb * w;
        weight += w;
    }
    return vec4f(total / weight, center.a);
}

// MIT License
// Copyright (c) 2010-2026 three.js authors
// Copyright (c) 2026 three-rs-wasm contributors
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

// Reference weights follow Three.js r187 and three-rs-wasm e66d38c.
// See the MIT notice at the end of this file.
// Five scene-linear highlight bands. The half-size extraction always happens
// before the first reduction, preserving small bright points in motion.
@group(0) @binding(0) var linear_filter: sampler;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var band1: texture_2d<f32>;
@group(0) @binding(3) var band2: texture_2d<f32>;
@group(0) @binding(4) var band3: texture_2d<f32>;
@group(0) @binding(5) var band4: texture_2d<f32>;
struct Kernel {
    scale: vec2<f32>,
    offset: vec2<f32>,
    lower: vec2<f32>,
    upper: vec2<f32>,
    centre: f32,
    taps: array<vec4<f32>,11>,
}
@group(0) @binding(6) var<uniform> kernel: Kernel;
override PAIRS: u32 = 3u;
override COMPACT: bool = false;

struct Screen {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex fn screen(@builtin(vertex_index) index:u32) -> Screen {
    let triangle = array(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.));
    let p = triangle[index];
    return Screen(vec4(p,0.,1.), p*vec2(.5,-.5)+.5);
}

fn sample_at(at:vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(source,linear_filter,at,0.);
}

@fragment fn extract(in:Screen) -> @location(0) vec4<f32> {
    let scene = sample_at(in.uv);
    let luminance = dot(scene.rgb,vec3(.2126,.7152,.0722));
    return scene*smoothstep(1.25,1.26,luminance);
}

@fragment fn blur(in:Screen) -> @location(0) vec4<f32> {
    var uv = in.uv;
    var color = vec3(0.);
    if COMPACT {
        uv = uv*kernel.scale+kernel.offset;
    } else {
        color = sample_at(uv).rgb*kernel.centre;
    }
    for (var i=0u;i<PAIRS;i++) {
        let tap = kernel.taps[i];
        var a = uv+tap.xy;
        var b = uv-tap.xy;
        if COMPACT && PAIRS>2u {
            a = clamp(a,kernel.lower,kernel.upper);
            b = clamp(b,kernel.lower,kernel.upper);
        }
        color += (sample_at(a).rgb+sample_at(b).rgb)*tap.z;
    }
    return vec4(color,1.);
}

fn band(image:texture_2d<f32>,point:vec2<f32>,stride:f32) -> vec4<f32> {
    var uv = point;
    if stride>0. { uv /= vec2<f32>(textureDimensions(image))*stride; }
    return textureSampleLevel(image,linear_filter,uv,0.);
}

fn bands(uv:vec2<f32>,core:vec4<f32>,compact:bool) -> vec4<f32> {
    // Precompute Three's radius weights in f32, including the last bit of
    // fma((1.2-w)-w,0.4,w) at w = 1, 0.8, 0.6, 0.4, 0.2. Strength is 0.22.
    return .22*(.68*core
        + .64000005*band(band1,uv,select(0.,4.,compact))
        + .60*band(band2,uv,select(0.,8.,compact))
        + .56000006*band(band3,uv,select(0.,16.,compact))
        + .52000004*band(band4,uv,select(0.,32.,compact)));
}

@fragment fn reference(in:Screen) -> @location(0) vec4<f32> {
    return bands(in.uv,sample_at(in.uv),false);
}

@fragment fn reconstruct(in:Screen) -> @location(0) vec4<f32> {
    // A separable four-coefficient interpolator paired with CORE in filter.rs.
    // Mirror its two bilinear taps on alternate pixels. Ordinary bilinear
    // magnification makes the tight highlight pulse during slow camera motion.
    let stride = 1./vec2<f32>(textureDimensions(source));
    let uv = (in.position.xy*.5+1.)*stride;
    let step = select(-stride,stride,(vec2<u32>(in.position.xy)&vec2(1u))==vec2(1u));
    let a = uv-step*.44089;
    let b = uv+step*.81284;
    let t = .3529551;
    let core = mix(mix(sample_at(a),sample_at(vec2(b.x,a.y)),t),
                   mix(sample_at(vec2(a.x,b.y)),sample_at(b),t),t);
    return bands(in.position.xy,core,true);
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

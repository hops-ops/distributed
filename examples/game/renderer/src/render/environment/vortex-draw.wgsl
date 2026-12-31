@group(1) @binding(1) var<uniform> vortex:VortexFrame;
@group(1) @binding(2) var<storage,read> volume_pixels:array<vec2<u32>>;
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{
    return vortex.plane.xyz+vortex.right.xyz*uv.x+vortex.up.xyz*(uv.y*2.-1.);
}
fn texel(p:vec2<i32>)->vec4<f32>{
    let q=vec2<u32>(clamp(p,vec2(0),vec2<i32>(VORTEX_SIZE)-1));
    return unpack4x8unorm(volume_pixels[q.y*VORTEX_SIZE.x+q.x].x);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let pos=vec2(s.uv.x*.5+.5,s.uv.y)*vec2<f32>(VORTEX_SIZE)-.5;
    let p=vec2<i32>(floor(pos));let f=fract(pos);
    let sample=mix(mix(texel(p),texel(p+vec2(1,0)),f.x),mix(texel(p+vec2(0,1)),texel(p+vec2(1)),f.x),f.y);
    return palette_output(vec4(sample.rgb/max(.001,sample.a),sample.a));
}

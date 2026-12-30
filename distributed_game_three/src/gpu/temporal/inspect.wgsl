// Red marks a cut or edit. Static geometry is grey, camera motion blue
// and object motion green. Intensity corresponds to pixels per frame.
@group(1) @binding(0) var vectors: texture_2d<f32>;
@group(1) @binding(1) var nearest: sampler;

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let v = textureSampleLevel(vectors, nearest, uv, 0.);
    if v.z < .5 { return vec4(1., .015, .015, 1.); }
    let pixels = length(v.xy * .5 * vec2<f32>(textureDimensions(vectors)));
    let highlight = select(vec3(.05, .35, 1.), vec3(.05, 1., .2), v.w > .5);
    return vec4(mix(vec3(.16), highlight, clamp(pixels * .16, 0., 1.)), 1.);
}

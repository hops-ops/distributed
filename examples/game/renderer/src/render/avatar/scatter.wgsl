// One direction of a blur of the light on flat skin (scatter.rs): four taps to each side,
// three standard deviations in all. Texels without skin have no weight, and get the light
// of the skin next to them, for whoever reads between them.
@group(0) @binding(0) var<uniform> along:vec2<f32>;
@group(0) @binding(1) var light:texture_2d<f32>;
@group(0) @binding(2) var between:sampler;

struct Place {@builtin(position) clip:vec4<f32>,@location(0) uv:vec2<f32>}
@vertex fn cover(@builtin(vertex_index) i:u32)->Place {
    let p=vec2(f32((i<<1u)&2u),f32(i&2u));
    return Place(vec4(p*2.-1.,0.,1.),vec2(p.x,1.-p.y));
}
@fragment fn blur(at:Place)->@location(0) vec4<f32> {
    var sum=textureSampleLevel(light,between,at.uv,0.);
    let span=select(1.2,sum.a,sum.a>0.);
    for(var i=1;i<=4;i++) {
        let x=.75*f32(i);
        let away=along*x/span;
        sum+=exp(-.5*x*x)*(textureSampleLevel(light,between,at.uv+away,0.)
                          +textureSampleLevel(light,between,at.uv-away,0.));
    }
    return vec4(sum.rgb/max(sum.a,1.e-6),select(0.,1.,sum.a>0.))*span;
}

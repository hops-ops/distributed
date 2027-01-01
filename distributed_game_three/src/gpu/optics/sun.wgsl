@group(1) @binding(2) var sun_depth:texture_depth_2d;

fn sunlight(h:vec4<f32>,soft:f32)->f32 {
    if params[8].w<.5 {return 1.;}
    let ndc=h.xyz/h.w;
    let at=ndc.xy*vec2(.5,-.5)+.5;
    if any(at<=vec2(0.)) || any(at>=vec2(1.)) || ndc.z<0. || ndc.z>=1. {return 1.;}
    let size=vec2<i32>(textureDimensions(sun_depth));
    let p=vec2<i32>(at*vec2<f32>(size));
    let z=textureLoad(sun_depth,min(p,size-1),0);
    return mix(1.,smoothstep(-soft,soft,z-ndc.z+.35*soft),edge_weight(at));
}

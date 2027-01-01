// How far a stroke reached, for as long as it lasts: a pale edge on the ground that thins
// out. uv: across the stroke, and from the one who strikes outward.
fn deform(p:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let left=clamp(u.custom[0].x,0.,1.);
    let edge=smoothstep(mix(.93,.72,left),.97,s.uv.y)*(1.-smoothstep(.975,1.,s.uv.y));
    let ends=1.-smoothstep(.45,1.,abs(2.*s.uv.x-1.));
    let day=clamp(climate.sun.w+climate.optics.w*.40,.12,1.);
    return palette_output(vec4(vec3(.78,.86,.90)*day,.38*left*edge*ends));
}

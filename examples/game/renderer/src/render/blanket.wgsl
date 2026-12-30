// The snow on walls and roofs that are level (architecture/blanket.rs). It gets as
// thick as it has snowed. The first of `uv` is how high a corner is in it: 1 on top,
// less on its round rim, and 0 where it hangs down over the edge. The second is 1 in a bank
// (architecture/bank.rs), which knows by itself where a roof keeps snow away.
const RIM:f32=.55;
var<private> face:vec3<f32>;
fn thick(at:vec3<f32>,bank:f32)->f32 {
    return .13*smoothstep(.35,1.,deposition(at+vec3(0.,60.*bank,0.)).x);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    let at=(u.model*vec4(p,1.)).xyz;
    // Without any it is a little below what it lies on.
    return p+vec3(0.,uv.x*thick(at+vec3(0.,.05,0.),uv.y)-.004*(1.-uv.y),0.);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32> {
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let high=thick(s.position,s.uv.y);
    if high<.004 || dither<opened(s) {discard;}
    // It falls off in places, and hangs lower in others.
    let q=s.local_position;
    let lumps=stone_noise(q,260.);
    let small=stone_noise(q,900.);
    if s.uv.y<.5 && s.uv.x<RIM*(.10+.75*smoothstep(.35,.75,.7*lumps+.3*small)) && s.local_normal.y<.6 {discard;}
    face=stone_face(normalize(s.normal),s.view_position,.020*lumps,1.);
    return vec4(snow_at(s,1.),1.);
}

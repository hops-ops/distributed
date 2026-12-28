// The snow on walls and roofs that are level (architecture/blanket.rs). It gets as
// thick as it has snowed. The first of `uv` is how high a corner is in it: 1 on top,
// less on its round rim, and 0 where it hangs down over the edge.
const RIM:f32=.55;
var<private> face:vec3<f32>;
fn thick(at:vec3<f32>)->f32 {return .13*smoothstep(.35,1.,deposition(at).x);}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    let at=(u.model*vec4(p,1.)).xyz;
    // Without any it is a little below what it lies on.
    return p+vec3(0.,uv.x*thick(at+vec3(0.,.05,0.))-.004,0.);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32> {
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let high=thick(s.position);
    if high<.004 || dither<opened(s) {discard;}
    // It falls off in places, and hangs lower in others.
    let q=s.local_position;
    let lumps=stone_noise(q,260.);
    let small=stone_noise(q,900.);
    if s.uv.x<RIM*(.10+.75*smoothstep(.35,.75,.7*lumps+.3*small)) && s.local_normal.y<.6 {discard;}
    let near=1.-smoothstep(6.,20.,length(s.view_position));
    let relief=.020*lumps+(.006*small+.002*stone_noise(q,4200.))*near;
    face=stone_face(normalize(s.normal),s.view_position,relief,1.);
    return vec4(SNOW*(.90+.08*lumps+.04*small),1.);
}

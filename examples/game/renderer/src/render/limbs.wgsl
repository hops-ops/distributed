// How the parts of a guardian move: with its limbs (gait.wgsl), until it falls
// apart. Then each stone has a joint of its own, and `u.custom[6].x` says how far it
// let go.
var<private> before:vec3<f32>;
var<private> after:vec3<f32>;
var<private> part:vec2<f32>;
fn carry(p:vec3<f32>)->vec3<f32>{
    let loose=u.custom[6].x;
    if loose>=1. {return p;}
    return mix(gait(p,vec3(0.),part),p,loose);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    before=p; part=uv;
    after=carry(p);
    return after;
}
// Only the picture asks for this, not the shadows.
fn transform_vertex_normal(n:vec3<f32>)->vec3<f32>{return normalize(carry(before+.01*n)-after);}

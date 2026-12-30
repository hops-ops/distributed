// The CPU supplies this tier's mineral pigment and joint occlusion.
// Hits, wind-up, luminous eyes, limb motion and collapse stay live.
fn shade(s:VertexOut,base:vec4f)->vec4f {
    if in_the_way(s) {discard;}
    let metal=i32(round(s.uv.y))%8==2;
    let value=s.color.rgb*s.color.rgb*select(1.,1.25,metal);
    let charge=u.custom[1].w*u.custom[1].w;
    let warm=value+vec3f(.53,.058,.012)*charge;
    return vec4f(mix(warm,vec3f(.99,.82,.57),.75*u.custom[3].x),1.);
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface {
    var out=input;
    let kind=i32(round(s.uv.y))%8;
    if kind==6 {
        out.emissive+=s.color.rgb*s.color.rgb*(1.8+u.custom[1].w)*(1.-.97*u.custom[6].x);
    }
    if kind==2 {out.metalness=.41;out.roughness=.36;}
    return out;
}

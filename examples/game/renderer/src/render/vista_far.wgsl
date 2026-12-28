// The rooms around the hero draw their own ground. A cliff there may stand lower than
// this coarse sheet, so its rim hangs down in front of the sky between the two.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return p-vec3(0.,select(0.,40.,ahead((u.model*vec4(p,1.)).xyz)<REACH-1.),0.);
}
fn ahead(p:vec3<f32>)->f32{return max(abs(p.x),abs(p.z));}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if ahead(s.position)<REACH-7.9 {discard;}
    let n=normalize(s.local_normal)*vec3(1.,1.,-1.);
    return vec4(vista(s.uv1*40.,s.uv,s.position.y,n,length(s.view_position),s.position-u.camera.xyz),1.);
}

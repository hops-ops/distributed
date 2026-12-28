fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    // The rooms around the hero draw their own ground.
    if max(abs(s.position.x),abs(s.position.z))<REACH {discard;}
    let n=normalize(s.local_normal)*vec3(1.,1.,-1.);
    return vec4(vista(s.uv1*40.,s.uv,s.position.y,n,length(s.view_position),s.position-u.camera.xyz),1.);
}

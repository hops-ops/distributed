// Rising ground goes over into the mountain that it is from afar.
fn transform_output(c:vec4<f32>)->vec4<f32>{
    let s=fragment_surface;
    let there=ground_present(s.position);
    if there>=1. || s.position.y<1. || underground(s.position)>.5 {return aired(c,s);}
    let n=normalize(s.local_normal)*vec3(1.,1.,-1.);
    let far=vista(s.uv1*40.,s.uv,s.position.y,n,s.position-u.camera.xyz);
    return vec4(mix(far,hazed(c.rgb,s),there),c.a);
}

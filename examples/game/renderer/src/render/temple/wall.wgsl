// The halls themselves. The mesh is the first three cuts, so everything in the
// halls meets them at the right depth. The shader goes on from its surface.
fn contact(s:VertexOut)->f32{
    // The light overhead falls on no stone. It is there for the shadows that
    // the living cast on the floor.
    for(var i=0u;i<light_count();i++){
        if u.shadow_params[i].x>0. {return mix(.38,1.,shadow_visibility(i,s.position,vec3(0.,1.,0.)));}
    }
    return 1.;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let ray=s.position-u.camera.xyz;
    let d=normalize(ray)*vec3(1.,1.,-1.);
    let p=(s.local_position+u.custom[0].xyz)*.1;
    return palette_output(vec4(temple(p,d,length(ray)*.1,u.custom[1].xy,contact(s)),1.));
}

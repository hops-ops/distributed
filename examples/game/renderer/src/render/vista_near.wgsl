// The scene's fog has already been mixed in by depth. On rising ground, trade
// its even colour for the mountain it hides.
fn transform_output(c:vec4<f32>)->vec4<f32>{
    let s=fragment_surface;
    let fog=smoothstep(u.fog_params.y,u.fog_params.z,-s.view_position.z);
    if fog<=0. || s.position.y<1. {return c;}
    if underground(s.position)>.5 {return cave_air(c);}
    let n=normalize(s.local_normal)*vec3(1.,1.,-1.);
    let far=vista(s.uv1*40.,s.uv,s.position.y,n,length(s.view_position),u.fog_color.rgb);
    return vec4(c.rgb+(far-u.fog_color.rgb)*fog,c.a);
}

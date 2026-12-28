// The haze has been mixed in by depth, in one colour. It is brighter toward a
// low sun, has the colour of a mountain before one, and the air of a cave is dark.
fn cave_air(c:vec4<f32>)->vec4<f32> {
    if climate.caves[0].z>1.5 {return c;} // the haze of the temple is its own
    let s=fragment_surface;
    let fog=smoothstep(u.fog_params.y,u.fog_params.z,-s.view_position.z);
    if fog<=0. {return c;}
    let ray=s.position-u.camera.xyz;
    var air=behind(ray);
    let hill=hidden(ray);
    if hill>0. {
        let far=ray*max(1.,u.fog_params.z/length(ray));
        air=mix(air,hillside(far,u.camera.y+far.y),hill);
    }
    air*=1.-.94*underground(s.position);
    return vec4(c.rgb+fog*(air-u.fog_color.rgb),c.a);
}

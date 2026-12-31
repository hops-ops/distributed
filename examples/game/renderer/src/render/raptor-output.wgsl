// The game canvas is display RGB. Take the renderer's fog, if there is any, out of the
// light, and mix it in after bright cloud and snow reflections are in the display range.
fn transform_output(c:vec4<f32>)->vec4<f32>{
    let fog=select(0.,smoothstep(u.fog_params.y,u.fog_params.z,-fragment_surface.view_position.z),u.fog_params.x==1.);
    if vanished(fragment_surface.position) {discard;}
    if fog>=.99999 {return vec4(u.fog_color.rgb,c.a);}
    let light=max((c.rgb-u.fog_color.rgb*fog)/(1.-fog),vec3(0.));
    if cinematic() {return of_room_linear(vec4(mix(light,u.fog_color.rgb,fog),c.a+fibre_fill));}
    let rgb=srgb_output(light/(1.+.43*light));
    return of_room(vec4(mix(rgb,u.fog_color.rgb,fog),c.a+fibre_fill));
}

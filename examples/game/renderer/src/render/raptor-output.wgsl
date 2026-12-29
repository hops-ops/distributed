// The game canvas is display RGB. Take the renderer's fog out of the light, and
// mix it in after bright cloud and snow reflections are in the display range.
fn transform_output(c:vec4<f32>)->vec4<f32>{
    let fog=select(0.,smoothstep(u.fog_params.y,u.fog_params.z,-fragment_surface.view_position.z),u.fog_params.x==1.);
    var haze=vec3(0.);
    if fog>0. {haze=air_at(fragment_surface.position,u.fog_params.z);}
    if fog>=.99999 {return vec4(haze,c.a);}
    let light=max((c.rgb-u.fog_color.rgb*fog)/(1.-fog),vec3(0.));
    let rgb=srgb_output(light/(1.+.43*light));
    return vec4(mix(rgb,haze,fog),c.a+fibre_fill);
}

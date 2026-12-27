// The game canvas is display RGB. Apply the room's radial haze after
// mapping bright cloud and snow reflections into the display range.
fn transform_output(c:vec4<f32>)->vec4<f32>{
    var light=c.rgb;
    var fog=0.;
    if u.fog_params.x==1. {
        let p=fragment_surface.view_position;
        let near=u.fog_params.y;
        let far=u.fog_params.z;
        let axial=smoothstep(near,far,-p.z);
        fog=clamp((length(p)-near)/(far-near),0.,1.);
        if axial>=.99999 || fog>=1. {return vec4(u.fog_color.rgb,c.a);}
        light=(light-u.fog_color.rgb*axial)/(1.-axial);
    }
    light=max(light,vec3(0.));
    let rgb=srgb_output(light/(1.+.43*light));
    return vec4(mix(rgb,u.fog_color.rgb,fog),c.a);
}

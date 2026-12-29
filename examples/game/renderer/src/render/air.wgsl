// The haze has been mixed in by depth, in one colour. It is brighter toward a
// low sun, has the colour of a mountain before one, and the air of a cave is dark.
fn cave_air(c:vec4<f32>)->vec4<f32> {
    let s=fragment_surface;
    let fog=smoothstep(u.fog_params.y,u.fog_params.z,-s.view_position.z);
    if fog<=0. {return c;}
    return vec4(c.rgb+fog*(air_at(s.position,u.fog_params.z)-u.fog_color.rgb),c.a);
}
// The same for a program without such a last step. Its material asks for no fog.
fn aired(c:vec4<f32>,s:VertexOut)->vec4<f32> {
    let fog=smoothstep(climate.fog.x,climate.fog.y,-s.view_position.z);
    if fog<=0. {return c;}
    return vec4(mix(c.rgb,air_at(s.position,climate.fog.y),fog),c.a);
}
// What a thing goes over into that is `end` metres off.
fn air_at(p:vec3<f32>,end:f32)->vec3<f32> {
    if climate.caves[0].z>1.5 {return u.fog_color.rgb;} // the temple has its own haze
    let ray=p-u.camera.xyz;
    let hill=hidden(ray);
    var air=vec3(0.);
    if hill<1. {air=behind(ray);}
    if hill>0. {
        // As far as the end of the haze, or to where the plain is nearer.
        let far=ray*min(max(1.,end/length(ray)),max(1.,u.camera.y)/max(-ray.y,.0001));
        air=mix(air,hillside(far,u.camera.y+far.y),hill);
    }
    return air*(1.-.94*underground(p));
}
// What is brighter than a frame can hold levels off. It keeps its colour longer
// than its light, where each channel by itself would end in white.
fn held(c:vec3<f32>)->vec3<f32> {
    let most=max(c.r,max(c.g,c.b));
    if most<=.80 {return c;}
    let over=most-.80;
    let level=.80+.20*over/(over+.20);
    return mix(c*(level/most),vec3(level),.35*over/(over+1.));
}

// A light as it falls on a portrait: the way to it, in view space, and how much there is of
// it. A fire is a point, and the farther away the fainter, as the renderer has it.
struct VesperLight {way:vec3<f32>,color:vec3<f32>}
fn vesper_shines(i:u32)->bool {
    return light_type(i)<=1. && any(u.light_color[i].rgb>vec3(0.));
}
fn vesper_light(s:VertexOut,i:u32)->VesperLight {
    let color=u.light_color[i].rgb;
    if light_type(i)==0. {return VesperLight((u.view*vec4(u.light_position[i].xyz,0.)).xyz,color);}
    let to=(u.view*vec4(u.light_position[i].xyz,1.)).xyz-s.view_position;
    let far=max(length(to),1.e-4);
    let reach=u.light_params[i].x;
    let edge=select(1.,clamp(1.-pow(far/reach,4.),0.,1.),reach>0.);
    return VesperLight(to/far,color*edge*edge/max(pow(far,u.light_params[i].y),.01));
}

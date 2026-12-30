@group(1) @binding(0) var scene_depth:texture_depth_multisampled_2d;

fn point_at(p:vec2<i32>)->vec3<f32> {
    let d=textureLoad(scene_depth,clamp(p,vec2(0),vec2<i32>(params[1].xy)-1),0);
    let near=params[0].z;
    let far=params[0].w;
    let z=near*far/max(near,far*(1.-d)+near*d);
    return eye_ray(center_of(p))*z;
}
fn slope(p:vec2<i32>,step:vec2<i32>,q:vec3<f32>)->vec3<f32> {
    let before=q-point_at(p-step);
    let after=point_at(p+step)-q;
    return select(before,after,abs(after.z)<abs(before.z));
}
fn effect(uv:vec2<f32>)->vec4<f32> {
    let p=pixel(uv);
    let q=point_at(p);
    if q.z>=params[0].w*.999 {return vec4(0.,0.,0.,min(q.z,65000.));}
    let x=slope(p,vec2(1,0),q);
    let y=slope(p,vec2(0,1),q);
    // Pixel slopes shrink with both depth and inverse resolution. The
    // squared area of a valid near surface can be much less than 1e-10.
    let area=cross(x,y);
    let n=area*inverseSqrt(max(dot(area,area),1.e-30));
    return vec4(select(n,-n,dot(n,q)>0.),min(q.z,65000.));
}

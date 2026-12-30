// View space is right, up and forward. Only the inverse projection removes
// jitter. All colour and depth lookups remain in this frame's sample grid.
fn eye_ray(at:vec2<f32>)->vec3<f32> {
    return vec3(((at-params[1].zw)*2.-1.)*vec2(1.,-1.)*params[0].xy,1.);
}
fn eye_uv(point:vec3<f32>)->vec2<f32> {
    return (point.xy/(point.z*params[0].xy)*vec2(1.,-1.)+1.)*.5+params[1].zw;
}
fn unit(v:vec3<f32>)->vec3<f32> {
    return v*inverseSqrt(max(dot(v,v),1.e-10));
}
fn world_vector(v:vec3<f32>)->vec3<f32> {
    return params[3].xyz*v.x+params[4].xyz*v.y+params[5].xyz*v.z;
}
fn pixel(at:vec2<f32>)->vec2<i32> {
    return clamp(vec2<i32>(at*params[1].xy),vec2(0),vec2<i32>(params[1].xy)-1);
}
fn center_of(p:vec2<i32>)->vec2<f32> {
    return (vec2<f32>(p)+.5)/params[1].xy;
}
fn edge_weight(uv:vec2<f32>)->f32 {
    let d=min(uv,1.-uv);
    return smoothstep(.0,.095,min(d.x,d.y));
}
fn visible_depth(z:f32)->f32 {
    return 1.-smoothstep(params[11].w*.55,params[11].w,z);
}

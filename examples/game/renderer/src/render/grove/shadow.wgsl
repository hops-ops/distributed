// The shadow of a crown on the ground beside it.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let root=p+u.model[3].xyz;
    let sun=climate.sun.xyz;
    // On a slope it would hang in the air.
    if arriving(n)<=0. || sun.y<.06 || p.y>1.5 {return p;}
    let from_=normalize(sun.xz+vec2(1.e-6,0.));
    let along=from_*n.x*.62*uv.y*min(1./sun.y,4.);
    let across=vec2(-from_.y,from_.x)*n.x*.62*uv.x;
    let middle=root.xz-sun.xz/sun.y*n.y*.60;
    let at=vec3(middle.x+along.x+across.x,root.y+.05,middle.y+along.y+across.y)-u.camera.xyz;
    return placed(u.camera.xyz+at*(1.-min(.5,2./length(at))));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let ray=s.position-u.camera.xyz;
    let ragged=.35*sky_noise(s.uv*3.+40.*fract(s.local_normal.z));
    let there=1.-smoothstep(.45,1.,length(s.uv)+ragged);
    let dark=.62*climate.solar.w*far_below_clouds(ray)*smoothstep(.06,.2,climate.sun.y)*(1.-lost(length(ray),0.));
    return palette_output(vec4(vec3(.004,.008,.016),there*dark*arriving(s.local_normal)));
}

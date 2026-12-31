// All of it, laid down on the grass behind it.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let sun=climate.sun.xyz;
    if absent() || sun.y<.06 {return vec3(0.);}
    let at=(u.model*vec4(p,1.)).xyz;
    return before(vec3(at.x,.05,at.z)-vec3(sun.x,0.,sun.z)*at.y*min(1./sun.y,4.));
}
// Where two parts of it lie on each other it is no darker, so this is the land itself in shade.
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let there=arriving(s);
    if there<=0. {discard;}
    let ray=s.position-u.camera.xyz;
    let away=length(ray);
    let dark=.62*climate.solar.w*far_below_clouds(ray)*smoothstep(.06,.2,climate.sun.y)*(1.-lost(away,0.));
    return vec4(palette_radiance(country(ray,away))*(1.-dark),there);
}

// Bounded camera-facing fumaroles, stronger as precipitation cools the basalt.
// The plume clock is the actual lava flow and freezes with reduced motion.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let right=vec3(u.view[0].x,u.view[1].x,-u.view[2].x);
    let rise=uv.y;
    let wind=u.custom[3].xy*(.07/.082);
    let drift=vec3(wind.x,0.,wind.y)*rise*rise;
    return p+right*uv.x*(.55+rise*.9)+vec3(0.,rise*3.55,0.)+drift;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let v=s.uv.y;
    let phase=u.custom[0].z+dot(s.local_position.xz,vec2(.19,.14));
    let p=vec2(s.uv.x*2.,v*4.1-cut_flow()*2.3)+phase;
    let n=magma_noise(p)+.34*magma_noise(p*2.43+42.);
    let wisps=magma_noise(p*.48+6.);
    let x=s.uv.x+(wisps-.5)*v*.8;
    let shape=exp(-x*x*5.7)*smoothstep(.09,.42,v)*(1.-smoothstep(.48,1.,v));
    let visibility=1.-smoothstep(19.,46.,length(s.view_position));
    let quench=u.custom[3].z+.37*u.custom[3].w;
    let steam_rate=u.custom[1].w*.78+quench*smoothstep(.4,.86,u.custom[2].z)*.21;
    let density=(.075+steam_rate)*shape*smoothstep(.24,.88,n)*visibility*present(s.position);
    if density<.002 {discard;}
    let steam=mix(vec3(.14,.13,.13),vec3(.55,.58,.61),climate.sun.w);
    return palette_output(vec4(mix(steam,vec3(.85,.24,.033),(1.-smoothstep(.08,.35,v))*u.custom[1].y*.2),density));
}

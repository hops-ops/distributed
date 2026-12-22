fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    // Feather a sight line through canopies and columns between the camera
    // and the player. Actor UVs have y=0 and retain solid silhouettes.
    let v=s.view_position;
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let radius=mix(.45,1.28,clamp(-v.z*.115,0.,1.));
    let mask=(1.-smoothstep(.64,1.,length(v.xy)/radius))*smoothstep(.6,1.6,climate.edge.z+v.z);
    if s.uv.y > .5 && dither < .94*mask {discard;}
    let p=s.local_position;
    let chips=sin(p.y*38.+2.*sin(p.z*4.1)+sin(p.x*2.7));
    let veins=sin(dot(p,vec3(6.,13.,3.))+1.4*chips);
    let warmth=s.uv.x*(.93+.12*sin(climate.field.x*9.+p.y));
    let frost=climate.ground.x*smoothstep(.32,.9,s.normal.y)*s.uv.y;
    return vec4(mix(base.rgb,vec3(.83,.9,.97),frost)*(1.+.042*veins+.018*chips-climate.haze.w*.12)+vec3(.95,.29,.03)*warmth,base.a);
}

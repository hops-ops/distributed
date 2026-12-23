// Blue ice has internal cloudy grains, bright edges and narrow branching
// crevasses. The fractured room mesh supplies the large plate boundaries.
fn ice_hash(p:vec2<f32>)->f32{return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
fn ice_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(mix(ice_hash(i),ice_hash(i+vec2(1.,0.)),h.x),mix(ice_hash(i+vec2(0.,1.)),ice_hash(i+1.),h.x),h.y);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let n=normalize(s.normal);let v=normalize(-s.view_position);
    let glint=pow(clamp(1.-abs(dot(n,v)),0.,1.),2.3);
    let daylight=0.42+0.58*climate.sun.w;
    let is_floe=u.custom[1].w<0.5;
    var grain:f32;
    var fissure:f32;
    var tint:vec3<f32>;
    if is_floe{
        let q=s.local_position.xz;
        let swirls=ice_noise(q*2.25);
        grain=ice_noise(q*11.+swirls*3.5)*0.66+ice_noise(q*38.)*0.34;
        let seam=abs(sin((q.x+0.23*sin(q.y*3.2+swirls))*11.2));
        fissure=(1.-smoothstep(0.025,0.105,seam))*0.28*(0.3+0.7*swirls);
        let opaque=s.color.y;
        tint=mix(vec3(0.17,0.43,0.58),vec3(0.69,0.84,0.88),smoothstep(0.13,0.95,grain*0.70+opaque*0.36));
        tint*=0.72+0.28*s.color.x;
        if s.color.z>0.5{tint=mix(vec3(0.045,0.21,0.34),vec3(0.46,0.73,0.83),s.uv.y);}
    }else{
        let q=vec2(s.uv.x*17.,s.uv.y*3.6);
        grain=ice_noise(q)*0.76+ice_noise(q*2.9)*0.24;
        fissure=(1.-smoothstep(0.02,0.1,abs(sin(s.uv.x*87.+grain*2.))))*0.25;
        tint=mix(vec3(0.11,0.39,0.61),vec3(0.73,0.91,0.98),smoothstep(0.08,0.86,grain));
    }
    let bubble=smoothstep(0.86,0.99,grain)*0.16;
    let glow=tint*daylight+glint*vec3(0.19,0.26,0.27)+bubble-fissure*vec3(0.13,0.19,0.22);
    return vec4(max(vec3(0.02),glow),1.);
}

// A sheet across the gateway of a drawn room, seen from the ordinary side.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let q=s.local_position.xy;
    let inset=opening(q);
    let gate=u.model[3].xz;
    let out=normalize(u.model[2].xz);
    // From within, and wherever the whole room is being drawn, it is clear.
    let drawn=look.room.w>0. && distance(gate-out*20.,look.room.xy)<1.;
    if inset<0. || dot(u.camera.xz-gate,out)<0. || drawn {discard;}
    let pixel=1./vec2<f32>(textureDimensions(viewport_depth));
    let v=(u.view*vec4(s.position,1.)).xyz;
    front=-v.z;
    // The sheet gives way where the hero steps through it.
    let hero=climate.wonder.zw-gate;
    let from_=q-vec2(dot(hero,normalize(u.model[0].xz)),1.1);
    let r=length(from_);
    let wave=sin(r*8.-climate.field.x*9.)*exp(-r*.75)*smoothstep(3.2,.3,abs(dot(hero,out)));
    let at=water_screen(v)+from_/max(r,.05)*vec2(1.,-1.)*wave*.05/front;
    let place=s.position-u.camera.xyz;
    let ray=normalize(place);
    if u.custom[0].x<.5 {
        // The painter's seal, stamped by the right jamb.
        let mark=abs(q-vec2(1.72,1.34))/.21;
        let side=max(mark.x,mark.y);
        let cut=step(.5,fract(sin(dot(floor(q/.07),vec2(12.99,78.23)))*43758.5));
        let seal=step(side,1.)*(1.-.85*cut*step(side,.82));
        let c=mix(painting(at,q,ray,pixel),vec3(.58,.045,.022)*mix(.26,1.,climate.sun.w),seal);
        let torn=smoothstep(.0,.03,inset-.10*veil_noise(q*7.));
        return aired(vec4(c*(1.+.25*wave),torn),s);
    }
    let rim=exp(-inset*9.)*(1.2+.3*sin(climate.field.x*2.+q.y));
    let c=neon(at,place,ray,pixel,gate)+mix(NEON_WARM,NEON_COOL,clamp(q.y/6.,0.,1.))*(rim+.35*max(wave,0.));
    return aired(vec4(c,1.),s);
}

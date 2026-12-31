// Still water on the lowest part of the floor: the bed shows through and the
// cave is mirrored in it. A drop falls now and then.
fn drops(p:vec2<f32>)->vec2<f32>{
    var slope=vec2(0.);
    for(var k=0;k<4;k++){
        let clock=climate.field.x*.21+f32(k)*.27;
        let turn=floor(clock);
        let at=(vec2(hash3(vec3(turn,f32(k),1.)),hash3(vec3(turn,f32(k),2.)))-.5)*15.;
        let age=fract(clock);
        let r=p-at;
        let far=length(r);
        let front=far-age*4.2;
        slope+=r/max(far,.05)*sin(front*17.)*exp(-front*front*9.)*exp(-age*3.6)*.16;
    }
    return slope;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let p=s.local_position;
    let ray=s.position-u.camera.xyz;
    let away=length(ray);
    let d=ray/away;
    let at=water_screen(s.view_position);
    let depth=(viewport_read_depth(at)+s.view_position.z)*max(-d.y,.02)*away/max(-s.view_position.z,.1);
    if depth<=0. {discard;}
    let t=climate.field.x;
    let still=1.-smoothstep(6.,26.,away);
    let a=rough(vec3(p.xz*2.1,t*.22));
    let b=rough(vec3(p.xz*5.3,t*.35+7.));
    let ripple=(a.yz*.010+b.yz*.012)*still+drops(p.xz);
    let n=normalize(vec3(ripple.x,1.,-ripple.y));
    var r=reflect(d,n);
    r.y=max(r.y,.02);
    // Whatever lies off the screen: dark rock, and the glow of crystal in it.
    let there=inward(r);
    let hue=tint(p+there*9.);
    let away_=vec3(.012,.016,.028)+hue*(.03+.10*pow(noise3(there*4.+p*.2),3.))
        +vec3(.55,.78,1.)*u.custom[0].z*.25*pow(max(dot(there,normalize(vec3(shaft_axis(u.custom[1].y),u.custom[1].y).xzy-p)),0.),24.);
    let seen=water_reflection(s.view_position,normalize(r),palette_radiance(away_),1.);
    let bed=viewport_read_color(at+ripple*.02*water_edge(at))*exp(-depth*vec3(5.,2.4,1.9))+palette_radiance(vec3(0.,.008,.012));
    let fresnel=.10+.90*pow(1.-clamp(dot(-d,n),0.,1.),3.);
    return vec4(mix(bed,seen,fresnel),smoothstep(0.,.03,depth));
}

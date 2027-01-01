// A portable canvas for warm-ups on level arena ground. The room provides
// illumination. Soles and hips drive the small contact shadows on the cloth.
fn ink(d:f32,width:f32,aa:f32)->f32 {
    return 1.-smoothstep(width,width+aa,abs(d));
}
fn transform_output(value:vec4<f32>)->vec4<f32> {
    let lane=u.custom[6];
    let rel=fragment_surface.position.xz-lane.xy;
    let p=vec2(dot(rel,vec2(lane.w,-lane.z)),dot(rel,lane.zw));
    let r=length(p);
    let aa=max(.001,fwidth(r));
    let grid=max(vec2(.001),fwidth(p));
    let grain=fract(52.9829189*fract(dot(floor(fragment_surface.clip.xy),vec2(.06711056,.00583715))))-.5;
    let az=atan2(p.y,p.x);
    let inner=ink(r-.81,.009,aa);
    let border=ink(r-2.8,.032,aa)+ink(r-2.72,.006,aa);
    let trim=ink(r-3.13,.007,aa);
    let divider=ink(abs(p.x)-.47,.023,grid.x)*ink(p.y,.24,grid.y);
    let diamonds=ink(abs(p.x)+abs(p.y)-.16,.009,aa);
    let ticks=ink(sin(az*36.),.09,.16)*ink(r-2.93,.031,aa);
    var c=mix(vec3(.027,.11,.126),vec3(.013,.044,.063),smoothstep(2.79,2.81,r));
    c*=1.-.24*smoothstep(3.15,3.21,r);
    c+=vec3(.47,.33,.14)*(.91*border+.67*diamonds+.72*trim+.73*ticks);
    c+=vec3(.50,.51,.42)*.68*inner;
    c+=select(vec3(.13,.65,.54),vec3(.87,.28,.14),p.x>0.)*divider;
    let weave=cos(p.x*450.)*sin(p.y*450.)*(1.-smoothstep(.004,.014,max(grid.x,grid.y)));
    c*=1.+weave*.040+grain*.083;
    for(var i=0;i<6;i++) {
        let b=u.custom[i];
        let d=p-b.xy;
        if i<2 {
            let body=d*vec2(.85,1.27);
            let h=clamp(b.z,0.,1.3);
            c*=1.-(.72-.31*h)*exp(-dot(body,body)*(3.+h));
        } else {
            let boot=d*vec2(.69,1.15);
            c*=1.-.86*exp(-dot(boot,boot)*55.-14.*max(0.,b.z));
        }
    }
    return vec4(c*value.rgb,1.);
}

// Fixed studio cyclorama, engraved meridians and a contact shadow.
fn hairline(distance: f32, half_width: f32, aa: f32) -> f32 {
    return 1.-smoothstep(half_width,half_width+aa,abs(distance));
}
fn transform_output(value:vec4<f32>)->vec4<f32>{
    let p=fragment_surface.position;
    let back=p.xy-vec2(0.,1.38);
    let d=length(back);
    let r=length(p.xz);
    let aa=max(.001,fwidth(d));
    let fa=max(.002,fwidth(r));
    let preset=u.custom[0].x;
    let air=u.custom[0].y;
    let angle=u.custom[0].z;
    var brass=vec3(.82,.65,.37);
    let grain=fract(52.9829189*fract(dot(floor(fragment_surface.clip.xy),vec2(.06711056,.00583715))))-.5;
    let halo=exp(-1.1*dot(back*vec2(1.,.69),back*vec2(1.,.69)));
    let stars=hairline(d-1.18,.001,aa)+hairline(d-1.219,.0005,aa);
    let az=atan2(back.y,back.x);
    let grad=hairline(sin(az*48.),.032,.12)*smoothstep(1.185,1.19,d)*(1.-smoothstep(1.21,1.216,d));
    var dark=vec3(.024,.049,.057);
    var light=vec3(.145,.205,.209);
    var bounce=vec3(.048,.08,.106);
    var side=-1.;
    if preset==1. {
        dark=vec3(.078,.036,.045);
        light=vec3(.302,.155,.095);
        bounce=vec3(.194,.092,.037);
        side=1.;
    } else if preset==2. {
        dark=vec3(.013,.024,.061);
        light=vec3(.076,.132,.238);
        bounce=vec3(.036,.103,.24);
        brass=vec3(.58,.74,.91);
    }
    let veil=back-vec2(side*1.06,.46);
    var c=dark+light*halo+bounce*exp(-1.17*dot(veil,veil));
    c+=brass*(stars*.18+grad*.18);
    if p.y<-.0209 {
        c=dark+light*.87*exp(-1.15*r*r);
        let ring=hairline(r-.59,.0029,fa)+hairline(r-.64,.0016,fa);
        c+=brass*ring*.26;
        let shadow=length(p.xz*vec2(1.,1.4));
        c*=1.-(.69-.34*air)*exp(-(12.-5.*air)*shadow*shadow);
        let local=mat2x2<f32>(cos(angle),sin(angle),-sin(angle),cos(angle))*p.xz;
        let shoe=length((vec2(abs(local.x),local.y)-vec2(.126,.018))*vec2(1.,.57));
        c*=1.-.74*(1.-air)*exp(-99.*shoe*shoe);
    }
    return vec4(c+.014*grain,1.);
}

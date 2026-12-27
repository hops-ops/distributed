fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{return p*1200.;}
fn sky_rand(p:vec2<f32>)->f32 {
    var a=fract(p.xyx*vec3(.1031,.1030,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn sky_noise(p:vec2<f32>)->f32 {
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    return mix(mix(sky_rand(i),sky_rand(i+vec2(1.,0.)),h.x),
               mix(sky_rand(i+vec2(0.,1.)),sky_rand(i+vec2(1.)),h.x),h.y);
}
fn billow(p:vec2<f32>)->f32 {
    let q=mat2x2<f32>(1.64,1.27,-1.27,1.64);
    let b=q*p;
    let c=q*b;
    let d=q*c;
    return .51*sky_noise(p)+.255*sky_noise(b)+.134*sky_noise(c)+.067*sky_noise(d)+.034*sky_noise(q*d);
}
fn stars(ray:vec3<f32>,moon:f32)->vec3<f32>{
    // Stereographic projection, with two independent star populations.
    let p=ray.xz/(1.+max(ray.y,0.));
    var light=vec3(0.);
    for(var i=0;i<2;i++){
        let uv=p*mix(115.,283.,f32(i));
        let k=floor(uv);
        let pos=fract(uv)-.2-.6*vec2(sky_rand(k+41.),sky_rand(k-53.));
        let mag=smoothstep(.935,.996,sky_rand(k));
        let twinkle=.85+.15*sin(climate.field.x*2.1+dot(k,vec2(77.,1.)));
        light+=mix(vec3(.64,.81,1.),vec3(1.,.83,.59),sky_rand(k+71.))*mag*twinkle*exp(-dot(pos,pos)*mix(260.,110.,f32(i)));
    }
    let dust=billow(p*17.);
    let band=dot(ray,vec3(.48,.45,.76))+.17*dust;
    light+=vec3(.11,.15,.27)*dust*exp(-band*band*15.);
    let crater=sky_noise(p*310.)*.12;
    light+=vec3(.72,.85,1.)*((1.-crater)*smoothstep(.99985,.99989,moon)+.36*pow(moon,700.)+.15*pow(moon,48.));
    return light*smoothstep(.01,.15,ray.y);
}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let r=normalize(s.local_position);
    let sun=climate.sun.xyz;
    let day=climate.sun.w;
    var light=air(r);
    let dark=1.-smoothstep(-.24,-.08,sun.y);
    if climate.moon.w>.01 {
        let veil=aurora(r,22,.15+.7*fract(52.9829*fract(dot(floor(s.clip.xy),vec2(.06711,.00584)))));
        // The faint stars behind a bright fold are lost in it.
        let lights=stars(r,max(0.,dot(climate.moon.xyz,r)))*dark*(1.-.7*veil.g)+veil;
        light+=linear(lights)*(1.-climate.glow.w);
    }
    // The disc is far brighter than the frame can hold, so it blooms.
    let off=acos(clamp(dot(sun,r),-1.,1.));
    let clear=1.-climate.glow.w;
    light+=climate.solar.rgb*clear*smoothstep(-.012,.03,sun.y)*(40.*smoothstep(.0085,.0062,off)+.0022/(off*off+.0004)*exp(-off*5.));
    light=cloudy(r,light);
    // Faint primary rainbow opposite the sun following a shower.
    let arc=dot(-sun,r)-.747;
    let bands=(arc+vec3(.012,0.,-.012))*vec3(85.,92.,84.);
    light+=climate.optics.y*day*exp(-bands*bands)*.28;
    light=ranges(r,light);
    if r.y<.010 {
        // The plain from the last room to the woods, with paler and darker meadows.
        let away=r.xz/max(-r.y,.003);
        let meadow=billow(away*.10)-.45+.5*(billow(away*.031+7.)-.45);
        let plain=linear(far_land(r))*(1.+.9*meadow*smoothstep(-.004,-.010,r.y));
        light=mix(plain,light,smoothstep(0.,.010,r.y));
    }
    // Not even the finest steps of the screen may show in it.
    let grain=(sky_rand(s.clip.xy)+sky_rand(s.clip.yx+17.)-1.)/255.;
    return vec4(shown(max(light,vec3(0.)))+grain,1.);
}

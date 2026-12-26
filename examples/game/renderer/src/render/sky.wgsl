// The build script integrates Rayleigh, aerosol and ozone paths including
// multiple scattering. Warp coordinates toward twilight and the solar disc.
@group(1) @binding(1) var<storage,read> daylight_lut:array<u32>;
@group(1) @binding(2) var<storage,read> cloud_pages:array<u32>;
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{return p*1200.;}
fn air_row(i:u32,u:vec2<f32>)->vec3<f32>{
    let a=mix(unpack4x8unorm(daylight_lut[i]),unpack4x8unorm(daylight_lut[i+1u]),u.x);
    let b=mix(unpack4x8unorm(daylight_lut[i+40u]),unpack4x8unorm(daylight_lut[i+41u]),u.x);
    return mix(a,b,u.y).rgb;
}
fn daylight(ray:vec3<f32>)->vec3<f32>{
    let sun=climate.sun.xyz;
    let az=clamp(dot(ray.xz,sun.xz)/max(.00001,length(ray.xz)*length(sun.xz)),-1.,1.);
    let uv=clamp(vec3(39.*sqrt(max(0.,ray.y)),12.+32.*sign(sun.y)*sqrt(abs(sun.y)),15.*sqrt(.5-.5*az)),vec3(0.),vec3(39.,44.,15.));
    let ijk=min(vec3<u32>(uv),vec3<u32>(38u,43u,14u));
    let f=uv-vec3<f32>(ijk);
    let i=ijk.x+40u*ijk.y+1800u*ijk.z;
    return mix(air_row(i,f.xy),air_row(i+1800u,f.xy),f.z);
}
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
    light+=vec3(.72,.85,1.)*((1.-crater)*smoothstep(.99958,.99966,moon)+.36*pow(moon,360.)+.15*pow(moon,48.));
    return light*smoothstep(.01,.15,ray.y);
}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let r=normalize(s.local_position);
    let sun=climate.sun.xyz;
    let day=climate.sun.w;
    let night=climate.moon.w;
    let sunset=climate.air.w;
    let rain=climate.field.z;
    let fog=climate.air.y;
    let snow=climate.heat.x;
    let clouds=climate.air.x;
    let sun_cos=max(0.,dot(sun,r));
    let glow=pow(sun_cos,12.);
    let moon=max(0.,dot(climate.moon.xyz,r));
    let drift=climate.wind.zw*.00065;
    let p=r.xz*2.1/(max(r.y,0.)+.15)+drift;
    var clear=daylight(r)*vec3(.96,1.025,1.1);
    clear+=vec3(.055,.13,.18)*day*(1.-sunset);
    let warm=mix(vec3(.99,.88,.74),vec3(1.,.46,.185),sunset);
    clear=mix(clear,vec3(.027,.053,.128)+vec3(.058,.115,.17)*(1.-r.y),night);
    if night>.01 {
        let veil=aurora(r,22,.15+.7*fract(52.9829*fract(dot(floor(s.clip.xy),vec2(.06711,.00584)))));
        // The faint stars behind a bright fold are lost in it.
        clear+=stars(r,moon)*night*(1.-.7*veil.g)+veil;
    }
    let wisps=billow(p*vec2(.93,3.42)+drift*1.47);
    clear+=smoothstep(.48,.82,wisps)*.19*warm*day;
    let halo=glow*.36+.45*pow(sun_cos,72.)+.76*pow(sun_cos,730.);
    clear+=warm*day*halo;
    clear+=vec3(1.,.93,.71)*1.4*day*smoothstep(.99955,.99967,sun_cos);
    var sky=cloudy(r,clear);
    sky=mix(sky,mix(climate.haze.rgb,vec3(.36,.49,.6),.65),.52*snow+.39*fog);
    // Faint primary rainbow opposite the sun following a shower.
    let arc=dot(-sun,r)-.747;
    let bands=(arc+vec3(.012,0.,-.012))*vec3(85.,92.,84.);
    sky+=climate.optics.y*day*exp(-bands*bands)*.28;
    sky=mix(climate.haze.rgb,sky,smoothstep(-.053,.111,r.y));
    sky=ranges(r,sky);
    let grain=(sky_rand(s.clip.xy)-.5)/260.;
    return vec4(mix(climate.haze.rgb,sky,smoothstep(-.04,.04,r.y))+grain,1.);
}

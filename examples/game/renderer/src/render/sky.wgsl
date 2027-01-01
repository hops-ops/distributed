fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{return p*1200.;}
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
// Six-sided crystals of ice in the air bend light by at least 22 degrees: a ring about the sun
// whose inner edge is red, and a bright spot at each side of it. After wobble-fx,
// https://github.com/dxu/wobble-fx (MIT, Copyright (c) 2026 dxu).
fn halo(ray:vec3<f32>,sun:vec3<f32>)->vec3<f32>{
    let off=degrees(acos(clamp(dot(ray,sun),-1.,1.)));
    let past=vec3(off)-vec3(21.6,21.85,22.15);
    let ring=smoothstep(vec3(-.35),vec3(.3),past)*exp(-.85*max(past,vec3(0.)));
    let high=degrees(asin(ray.y)-asin(sun.y));
    let level=length(sun.xz);
    let around=degrees(acos(clamp(dot(ray.xz,sun.xz)/max(length(ray.xz)*level,.0001),-1.,1.)));
    let beyond=vec3(around)-vec3(21.5,22.1,22.9)/max(level,.4);
    let dogs=smoothstep(vec3(-.45),vec3(.35),beyond)*exp(-max(beyond,vec3(0.))*vec3(.8,.62,.55)-pow(high/.95,2.));
    // The crystals drift in patches. The colours overlap, so that only the edge shows any.
    let patchy=.45+.55*smoothstep(.2,.7,sky_noise(5.*ray.xz+.02*climate.wind.zw));
    return .5*patchy*mix(vec3(dot(ring,vec3(.34))),ring,.62)+.8*dogs+.02*exp(-.035*off);
}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let r=normalize(s.local_position);
    // The horizon completely covers the sky below it.
    let grain=(sky_rand(s.clip.xy)+sky_rand(s.clip.yx+17.)-1.)/255.;
    var land=vec3(0.);
    if r.y<.010 {let ground=meadows(r)*country(r,land_ahead(r)); land=select(linear(ground),palette_radiance(ground),cinematic());}
    if r.y<=0. {return vec4(sky_output(land)+grain*select(1.,.10,cinematic()),1.);}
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
    var disc=vec3(0.);
    if cinematic() {
        // The photosphere and optical aureole are both behind the clouds and
        // terrain. The HDR development blooms the emitter at its actual depth.
        light+=solar_aureole(r);
        disc=solar_disc(r);
    } else {
        light+=climate.solar.rgb*clear*smoothstep(-.012,.03,sun.y)*(40.*smoothstep(.0085,.0062,off)+.0022/(off*off+.0004)*exp(-off*5.));
    }
    let frost=smoothstep(.3,.8,deposition(u.camera.xyz).x)*clear*smoothstep(.02,.12,sun.y);
    if frost>.01 && off<.9 {light+=.55*frost*climate.solar.rgb*halo(r,sun);}
    light=cloud_composite(r,light,disc);
    // Faint primary rainbow opposite the sun following a shower.
    let arc=dot(-sun,r)-.747;
    let bands=(arc+vec3(.012,0.,-.012))*vec3(85.,92.,84.);
    light+=climate.optics.y*day*exp(-bands*bands)*.28;
    light=ranges(r,light);
    if r.y<.010 {light=mix(land,light,smoothstep(0.,.010,r.y));}
    return vec4(sky_output(max(light,vec3(0.)))+grain*select(1.,.10,cinematic()),1.);
}

fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{return p*1200.;}
fn cloudRand(p:vec2<f32>)->f32 {
    var a=fract(p.xyx*vec3(.1031,.1030,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn cloudNoise(p:vec2<f32>)->f32{
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    return mix(mix(cloudRand(i),cloudRand(i+vec2(1.,0.)),h.x),
               mix(cloudRand(i+vec2(0.,1.)),cloudRand(i+vec2(1.)),h.x),h.y);
}
fn billow(p:vec2<f32>)->f32 {
    let q=mat2x2<f32>(1.6,1.2,-1.2,1.6);
    return .54*cloudNoise(p)+.26*cloudNoise(q*p)+.14*cloudNoise(q*q*p)+.06*cloudNoise(q*q*q*p);
}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let weather=climate.field+vec4(0.,0.,climate.heat.x*.51,0.);
    let ray=normalize(s.local_position);
    let day=vec3(.085,.415,.70);
    let horizon=mix(vec3(.99,.819,.58),vec3(.46,.60,.66),weather.z);
    let upper=mix(day,vec3(.11,.17,.26),weather.z);
    let sun=max(dot(ray,normalize(vec3(-.82,.53,-.58))),0.);
    let drift=vec2(weather.x*.021,weather.x*.008);
    let p=ray.xz*2.2/(max(ray.y,0.)+.21)+drift;
    let cover=billow(p)*.83+.17*billow(p*3.8+drift);
    let clouds=smoothstep(.46-.23*weather.z,.66-.13*weather.z,cover);
    let light=mix(vec3(1.,.97,.86),vec3(.37,.45,.56),weather.z);
    var sky=mix(upper,light*(1.12-.27*cover),clouds);
    sky=mix(horizon,sky,smoothstep(-.04,.55,ray.y));
    sky+=vec3(1.,.76,.44)*(.35*pow(sun,14.)+.7*pow(sun,250.)+smoothstep(.998,.999,sun))*(1.-weather.z);
    // Ridges and distant atmospheric scattering hide the streamed edge.
    let ridge=billow(ray.xz*8.)*.22-.03;
    let mountain=mix(vec3(.29,.52,.53),vec3(.23,.32,.4),weather.z);
    sky=mix(sky,mountain,.58*(1.-smoothstep(ridge-.003,ridge+.002,ray.y)));
    let haze=climate.haze.rgb;
    return vec4(mix(haze,sky,smoothstep(-.01,.115,ray.y)),1.);
}

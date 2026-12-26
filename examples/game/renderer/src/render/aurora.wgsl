// Northern lights. The ray is sampled through a slab of sky, so the folds
// overhead and near the horizon keep one shape. The dome and the water's
// reflection share this file.
fn veil_noise(p:vec2<f32>)->f32{
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    var a=fract(vec4(i.x,i.x+1.,i.x,i.x+1.)*.1031);
    var b=fract(vec4(i.y,i.y,i.y+1.,i.y+1.)*.1030);
    let d=(a+b)*33.33+a*b;
    a=fract(a+d); b=fract(b+d*1.7);
    let n=fract((a+b)*(a*7.13+b*3.71)+d);
    return mix(mix(n.x,n.y,h.x),mix(n.z,n.w,h.x),h.y);
}
fn curtain(p:vec2<f32>,t:f32)->f32{
    let quiet=smoothstep(.22,.62,veil_noise(p*.013+t));
    if quiet==0. {return 0.;}
    let bend=vec2(veil_noise(p*.035+t),veil_noise(p*.035+vec2(7.,3.-t)))-.5;
    let q=p+bend*30.;
    let ridge=1.-abs(veil_noise(vec2(q.x*.022,q.y*.055+t*1.4))*2.-1.);
    if ridge<.66 {return 0.;} // too faint to see
    let rays=.30+.55*veil_noise(vec2(q.x*.55+t*6.,q.y*.05))+.45*pow(veil_noise(vec2(q.x*1.9-t*9.,q.y*.08)),2.);
    return pow(ridge,13.)*rays*quiet;
}
fn aurora(ray:vec3<f32>,samples:i32,jitter:f32)->vec3<f32>{
    let strength=climate.wonder.x*climate.moon.w;
    if strength<.01 || ray.y<.015 {return vec3(0.);}
    let t=climate.field.x*.05;
    var glow=vec3(0.);
    for(var i=0;i<samples;i++){
        // Samples crowd toward the hem, where the light changes fastest.
        let s=(f32(i)+jitter)/f32(samples);
        let h=s*s;
        let light=curtain(ray.xz*(22.+h*28.)/(ray.y+.08),t);
        if light==0. {continue;}
        let tint=mix(mix(vec3(.10,1.,.36),vec3(.04,.52,.72),smoothstep(.12,.5,h)),vec3(.80,.08,.55),smoothstep(.38,.92,h));
        glow+=tint*light*smoothstep(0.,.045,h)*(exp(-h*3.)+.9*exp(-h*22.))*2.*s;
    }
    // The frame has no tone mapping. Roll off before the hem turns white.
    return (1.-exp(-glow*(11./f32(samples))))*smoothstep(.015,.20,ray.y)*strength;
}

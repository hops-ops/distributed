// The longitudinal chart already follows the accelerating spring sheet.
// An integer-lattice noise field advects irregular ribbons through it.
fn fall_hash(p:vec2<f32>)->f32{
    let cell=vec2<i32>(p);
    var h=(bitcast<u32>(cell.x)*0x9e3779b9u) ^ (bitcast<u32>(cell.y)*0x85ebca6bu);
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    return f32((h^(h>>16u))>>8u)/16777216.;
}
fn fall_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let u=f*f*(3.-2.*f);
    return mix(mix(fall_hash(i),fall_hash(i+vec2(1.,0.)),u.x),mix(fall_hash(i+vec2(0.,1.)),fall_hash(i+1.),u.x),u.y);
}
fn fall_time(v:f32,t:f32)->f32{
    // The first sixth of the mesh runs over the shelf into the lip.
    // A translated travel-time coordinate never stretches with age.
    return 7.1*(v-0.16)-t*2.15;
}
fn fall_light(color:vec3<f32>)->vec3<f32>{
    let day=clamp(climate.sun.w,0.,1.);
    let moon=clamp(climate.moon.w,0.,1.);
    let cloudy=clamp(climate.air.x,0.,1.);
    let tint=mix(vec3(0.70,0.84,1.0),mix(vec3(1.),climate.solar.rgb,0.14),day);
    return color*tint*(0.32+0.63*day*(1.-0.17*cloudy)+0.13*moon);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let state=u.custom[0];let shape=u.custom[1];
    if shape.w>0.5{return p+vec3(0.,state.y,0.);}
    let t=uv.y;let liquid=1.-state.x;
    let fill=sqrt(clamp(u.custom[2].x,0.,1.));
    let width=0.43+0.06*sin(t*3.14159)+0.17*t*t*t;
    let taper=(2.*uv.x-1.)*shape.z*width*(1.-fill)*0.83;
    let travel=fall_time(t,state.z);
    let bend=fall_noise(vec2(uv.x*8.3,travel*0.52))-0.5;
    let eddy=fall_noise(vec2(uv.x*17.9+bend*1.25,travel*1.08))-0.5;
    let sway=(bend*0.067+eddy*0.033)*t*liquid-taper;
    return p+vec3(-shape.y*sway,state.y*t*t+fill*0.05*(1.-t),shape.x*sway);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if faded(s) {discard;}
    let state=u.custom[0];let shape=u.custom[1];let t=state.z;let liquid=1.-state.x;
    let delivery=clamp(u.custom[2].y,0.,1.);
    if shape.w>0.5{
        // Aerated impact water fans into broken arcs and short whitecap
        // islands. The center remains dense while the fringes mix with the pool.
        let q=s.uv*2.-1.;let r=length(q);
        let radial=q/max(r,0.06);
        let angle=atan2(q.y,q.x+0.00001);
        let flow=fall_noise(vec2(r*11.-t*2.1,angle*3.2));
        let breakup=fall_noise(q*vec2(19.,21.)+vec2(t*0.68,-t*0.43));
        let grain=fall_noise(q*39.+radial*flow*2.4+vec2(-t*1.1,t*0.8));
        let foam=smoothstep(0.24,0.68,0.58*flow+0.42*breakup);
        let core=exp(-r*r*3.7)*smoothstep(0.20,0.75,0.65*breakup+0.35*grain);
        let tongues=foam*smoothstep(0.29,0.69,grain)*(1.-smoothstep(0.22,0.99,r));
        let impact=state.w*0.18*exp(-r*r*3.2);
        let density=(1.04*core+0.81*tongues)*(0.10+0.90*delivery)*liquid+impact;
        if density<0.008{discard;}
        let white=clamp(0.40+0.55*foam+0.15*core,0.,1.);
        let color=fall_light(mix(vec3(0.29,0.49,0.55),vec3(0.97,0.99,1.),white));
        return vec4(color,clamp(density,0.,0.94));
    }
    let x=s.uv.x;let v=s.uv.y;
    let travel=fall_time(v,t);
    let plunge=smoothstep(0.42,0.98,v);
    // Nested longitudinal noise stretches coherent water ribbons without
    // the equal-sized sinusoidal lanes of a corrugated curtain. The lower
    // sheet entrains more air and crosses into finer, broken froth.
    let bend=fall_noise(vec2(x*4.7,travel*0.31))-0.5;
    let curl=fall_noise(vec2(x*8.1+bend*1.7,travel*0.73))-0.5;
    let channel=x+(0.095*bend+0.036*curl)*(0.35+0.65*v);
    let fold=fall_noise(vec2(channel*10.7,travel*0.33));
    let ribbons=fall_noise(vec2(channel*24.3+fold*1.6,travel*0.69));
    let flecks=fall_noise(vec2(channel*41.7+curl*1.5,travel*2.13));
    let roil=fall_noise(vec2(x*17.3+3.1*curl,travel*1.68));
    let bubbles=fall_noise(vec2(x*61.6+flecks*1.1,travel*4.11));
    let turbulence=mix(0.08*flecks,0.14*roil+0.05*bubbles,plunge);
    let white=smoothstep(0.35,0.82,0.36*fold+0.36*ribbons+0.20*flecks+turbulence+0.08*plunge);
    let edge_left=0.016+0.061*plunge*fall_noise(vec2(9.1,travel*0.73));
    let edge_right=0.016+0.064*plunge*fall_noise(vec2(71.2,travel*0.81));
    let edge=smoothstep(0.,edge_left,x)*(1.-smoothstep(1.-edge_right,1.,x));
    let frozen_lane=fall_noise(vec2(x*21.,shape.z*3.17));
    let sparse=(1.-clamp(u.custom[2].x,0.,1.))*0.25*plunge;
    if state.x>0.87 || (state.x>0.20 && frozen_lane<state.x*0.86) || edge<0.11 || (ribbons+0.16*fold<sparse && v>0.28) {discard;}
    let thickness=clamp(0.22+0.56*fold+0.18*ribbons,0.,1.);
    let water=mix(vec3(0.055,0.22,0.32),vec3(0.21,0.47,0.57),thickness);
    let air=mix(vec3(0.67,0.84,0.92),vec3(0.88,0.96,0.99),plunge);
    // Soft glints trace the turbulent water normal instead of a periodic
    // highlight. Cloud cover broadens the reflection, and moonlight is cool.
    let view=normalize(-s.view_position);
    let sun_view=normalize((u.view*vec4(climate.sun.xyz,0.)).xyz);
    let bisector=view+sun_view;
    let half_vector=bisector/max(length(bisector),0.0001);
    let angular=pow(abs(dot(normalize(s.normal),half_vector)),8.);
    let glints=smoothstep(0.65,0.9,0.65*ribbons+0.35*flecks)*angular*climate.sun.w*(1.-0.7*climate.air.x);
    let foam_burst=smoothstep(0.35,0.72,0.45*roil+0.30*flecks+0.25*bubbles);
    let aeration=clamp(white*0.86+plunge*(0.05+0.20*foam_burst),0.,0.94);
    let color=fall_light(mix(water,air,aeration))+vec3(0.25,0.29,0.31)*glints;
    return vec4(color,1.);
}

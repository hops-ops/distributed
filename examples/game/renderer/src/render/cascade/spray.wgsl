// cards() gives each parcel four identical anchor vertices and the three
// exact random values variation(i ^ 17/81/845). Recreate those in the
// vertex stage, then use the interpolated (constant) colors in the fragment.
fn parcel_random(index:u32,salt:u32)->f32{
    var h=index^salt;
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    return f32((h^(h>>16u))>>8u)/16777216.;
}
fn parcel_mist(seed:vec3<f32>)->bool{return seed.x>0.62;}
fn parcel_peak(seed:vec3<f32>,supply:f32,impact:f32)->f32{
    return (0.18+1.02*seed.y*seed.y)*(0.4+0.6*supply)+impact*0.14;
}
fn parcel_age(seed:vec3<f32>,clock:f32,supply:f32,impact:f32)->f32{
    let span=select(sqrt(8.*parcel_peak(seed,supply,impact)/9.81),1.25+0.95*seed.y,parcel_mist(seed));
    return fract(clock/span+seed.z*19.);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let state=u.custom[0];let shape=u.custom[1];let supply=clamp(u.custom[2].y,0.,1.);
    let index=tsl_vertex_index/4u;
    let seed=vec3(parcel_random(index,17u),parcel_random(index,81u),parcel_random(index,845u));
    let age=parcel_age(seed,state.z,supply,state.w);
    let mist=parcel_mist(seed);
    let right=vec3(u.view[0].x,u.view[1].x,-u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,-u.view[2].y);
    let q=p.xz-shape.xy;
    let push=q*age*(0.53+seed.y*1.07);
    let height=select(4.*age*(1.-age)*parcel_peak(seed,supply,state.w),age*(0.35+shape.z*0.38)*(0.38+0.62*supply),mist);
    let wind=climate.wind.xy*age*age*select(0.055,0.16,mist);
    let radius=select(0.006+0.010*seed.z,0.24+age*(0.50+0.35*seed.y),mist);
    let stretch=select(1.15+0.62*abs(2.*age-1.),0.72+0.32*seed.z,mist);
    return p+vec3(push.x+wind.x,state.y+height,push.y+wind.y)+right*uv.x*radius+up*(uv.y*2.-1.)*radius*stretch;
}
// Drops throw the sun back in a bow: red 42.4 degrees from the point opposite of it, blue
// inside of that at 40.7, a weaker one outside the other way round, and the air within is
// brighter. From Overclock.js, https://github.com/Cookiebubba/Overclock.js (MIT, Copyright
// (c) 2026 The engine contributors).
fn bow(c:f32)->vec3<f32>{
    let first=(vec3(.7390,.7480,.7590)+c)*vec3(105.,105.,95.);
    let second=(vec3(.6374,.6211,.5990)+c)*60.;
    return exp(-first*first)+.22*exp(-second*second)+.14*smoothstep(.745,.80,-c);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if faded(s) {discard;}
    let state=u.custom[0];let supply=clamp(u.custom[2].y,0.,1.);
    let seed=s.color.rgb;
    let age=parcel_age(seed,state.z,supply,state.w);
    let mist=parcel_mist(seed);
    let q=vec2(s.uv.x,s.uv.y*2.-1.);
    let r=dot(q,q);
    // Airborne drops have a saturated narrow glint, while the expanding
    // vapour parcel fades softly. Both expire at their physical travel time.
    let drop=exp(-r*2.1)*(1.-smoothstep(0.55,1.,r));
    let vapor=exp(-r*3.8)*(1.-smoothstep(0.60,1.,r));
    let density=select(drop,vapor,mist);
    let life=smoothstep(0.,0.075,age)*(1.-smoothstep(select(0.79,0.58,mist),1.,age));
    let liquid=1.-state.x;
    let alpha=density*life*select(0.18+0.62*supply,0.05+0.17*supply,mist)*liquid+density*life*state.w*0.12;
    if alpha<0.008{discard;}
    let day=clamp(climate.sun.w,0.,1.);
    let illumination=0.32+0.64*day*(1.-0.15*climate.air.x)+0.13*climate.moon.w;
    let glint=exp(-dot(q-vec2(-0.22,0.26),q-vec2(-0.22,0.26))*11.);
    let water=mix(vec3(0.70,0.76,0.79),vec3(1.),glint);
    let vapor_color=vec3(0.88,0.92,0.94);
    let tint=mix(vec3(0.70,0.84,1.),vec3(1.),day);
    // Most of the sun goes on through fine drops: the mist blazes against it.
    let toward=dot(normalize(s.position-u.camera.xyz),climate.sun.xyz);
    let sun=climate.solar.rgb*climate.solar.w*smoothstep(0.,.08,climate.sun.y)*(1.-.85*climate.air.x);
    let onward=.05/pow(1.52-1.44*toward,1.5);
    let thrown=sun*select(vec3(.25*glint),onward+.9*bow(toward),mist);
    return vec4(select(water,vapor_color,mist)*tint*illumination+thrown,clamp(alpha,0.,0.92));
}

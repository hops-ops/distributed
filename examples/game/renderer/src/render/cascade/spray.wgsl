// One small group of GPU-animated camera-facing drops and mist parcels at
// the foot of the cascade. The anchors and clock are room local.
fn parcel_seed(p:vec2<f32>)->f32{return fract(sin(dot(p,vec2(41.73,93.51)))*43758.5453);}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let state=u.custom[0];let shape=u.custom[1];let seed=parcel_seed(p.xz);
    let right=vec3(u.view[0].x,u.view[1].x,-u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,-u.view[2].y);
    let age=fract(state.z*(0.51+seed*0.61)+seed*19.);
    let mist=step(0.60,seed);
    let q=p.xz-shape.xy;
    let push=q*(age*(0.34+seed*1.14));
    let spray=(4.*age*(1.-age))*(0.28+0.94*seed+state.w*0.08);
    let vapor=age*(0.6+shape.z*0.4);
    let height=mix(spray,vapor,mist)*(0.38+0.62*u.custom[2].y);
    let wind=climate.wind.xy*age*age*0.08;
    let radius=mix(0.026+0.035*seed,0.15+age*0.35,mist);
    return p+vec3(push.x+wind.x,state.y+height,push.y+wind.y)+right*uv.x*radius+up*(uv.y*2.-1.)*radius;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let state=u.custom[0];
    let seed=fract(s.color.x*19.23+s.color.y*4.17);
    let q=vec2(s.uv.x,s.uv.y*2.-1.);
    let r=dot(q,q);
    let age=fract(state.z*(0.51+seed*0.61)+seed*19.);
    let density=exp(-r*4.1)*(1.-smoothstep(0.69,1.,r));
    let life=smoothstep(0.,0.12,age)*(1.-smoothstep(0.68,1.,age));
    let liquid=1.-state.x;
    let alpha=density*life*((0.06+0.53*u.custom[2].y)*liquid+state.w*0.12);
    if alpha<0.007{discard;}
    let light=0.44+0.56*climate.sun.w;
    return vec4(vec3(0.75,0.88,0.95)*light,alpha);
}

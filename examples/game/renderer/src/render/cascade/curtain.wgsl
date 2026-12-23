// The falling strip follows the surveyed spring lip and plunge point. Its
// chart follows acceleration along the drop; density and ice remain local.
fn fall_hash(p:vec2<f32>)->f32{
    return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);
}
fn fall_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let u=f*f*(3.-2.*f);
    return mix(mix(fall_hash(i),fall_hash(i+vec2(1.,0.)),u.x),mix(fall_hash(i+vec2(0.,1.)),fall_hash(i+1.),u.x),u.y);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let state=u.custom[0];let shape=u.custom[1];
    if shape.w>0.5{return p+vec3(0.,state.y,0.);}
    let t=uv.y;let liquid=1.-state.x;
    let fill=sqrt(clamp(u.custom[2].x,0.,1.));
    let width=0.43+0.06*sin(t*3.14159)+0.17*t*t*t;
    let taper=(2.*uv.x-1.)*shape.z*width*(1.-fill)*0.83;
    let sway=(fall_noise(vec2(uv.x*15.,t*11.-state.z*3.))-0.5)*0.055*t*liquid - taper;
    return p+vec3(-shape.y*sway,state.y*t*t+fill*0.05*(1.-t),shape.x*sway);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let state=u.custom[0];let shape=u.custom[1];let t=state.z;let liquid=1.-state.x;
    let light=0.48+0.52*climate.sun.w;
    if shape.w>0.5{
        let q=s.uv*2.-1.;let r=length(q);
        let swash=fall_noise(q*vec2(15.,15.)+vec2(t*0.83,-t*0.49));
        let filaments=fall_noise(q*27.+swash*3.0);
        let ring=pow(max(0.,sin(r*32.-t*6.+swash*2.4)),6.0);
        let foam=(1.-smoothstep(0.12,0.98,r))*smoothstep(0.29,0.79,swash)*0.53;
        let rings=ring*(1.-smoothstep(0.35,0.98,r))*0.57;
        let impact=state.w*0.17*exp(-r*r*3.2);
        let density=((foam+rings)*(0.10+0.90*u.custom[2].y)*liquid + impact)*smoothstep(0.25,0.69,filaments+0.42);
        if density<0.008{discard;}
        return vec4(mix(vec3(0.32,0.48,0.54),vec3(0.91,0.97,1.),clamp(foam+rings+0.36,0.,1.))*light,clamp(density,0.,0.86));
    }
    let v=s.uv.y;let x=s.uv.x;
    // A coherent longitudinal flow stays legible even when a fall is close
    // to the eye. Turbulent foam brightens toward the plunge rather than
    // relying on a stippled transparent sheet over the rock.
    // Advection uses a nonlinear spatial travel-time chart and a uniform
    // clock translation. Multiplying absolute time by the height-dependent
    // speed would make the spatial frequency grow without bound.
    let travel=5.0*(1.35*v-0.35*v*v);
    let warp=fall_noise(vec2(x*8.,v*4.-t*0.72));
    let broad=fall_noise(vec2(x*13.+warp*0.55,travel-t*1.8));
    let lanes=0.5+0.5*sin(x*69.+0.95*sin(v*16.-t*2.1)+warp*1.6);
    let lace=fall_noise(vec2(x*30.,travel*2.1-t*3.2));
    let foam=smoothstep(0.30,0.78,0.46*broad+0.35*lanes+0.19*lace+0.18*smoothstep(0.54,1.,v));
    let edge=smoothstep(0.,0.035,x)*(1.-smoothstep(0.965,1.,x));
    // The melting film occupies only irregular lanes between solid
    // growing ice columns. At complete freeze nothing is drawn here.
    let frozen_lane=fall_noise(vec2(x*21.,shape.z*3.17));
    let sparse=(1.-u.custom[2].x)*0.25;
    if state.x>0.87 || (state.x>0.20 && frozen_lane<state.x*0.86) || edge<0.11 || (lanes+0.23*lace<sparse && v>0.15) {discard;}
    let core=mix(vec3(0.09,0.33,0.41),vec3(0.89,0.97,1.),foam);
    let reflected=pow(max(0.,sin(x*112.+v*6.+t*2.6)),8.)*0.065;
    let rgb=core*light+vec3(reflected);
    return vec4(rgb,1.);
}

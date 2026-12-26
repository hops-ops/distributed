// Metre-scale courses, staggered on alternate rows. Fade mortar before
// perspective makes it narrower than a pixel.
const CITY:i32=128;
fn city_joint(at:vec2<f32>,pixel:f32)->f32 {
    let p=fract(at+vec2(.5*(floor(at.y)%2.),0.));
    let edge=min(p,1.-p);
    return 1.-smoothstep(.022-pixel,.042+pixel,min(edge.x,edge.y));
}

fn street(p:vec2<f32>,apron:vec2<f32>,c:vec3<f32>)->vec3<f32>{
    let axis=min(abs(p.x),abs(p.y));
    let road=1.-smoothstep(2.68,2.75,axis);
    let curb=1.-smoothstep(.09,.14,abs(axis-2.86));
    let q=select(p,p.yx,abs(p.x)>abs(p.y));
    let at=q*mix(vec2(1.25,1.25),vec2(2.5,4.),road);
    let grain=magma_hash(floor(at)).x;
    let pixel=max(apron.x,apron.y)*2.;
    let grout=city_joint(at,pixel)*(1.-smoothstep(.12,.6,pixel));
    let blocks=mix(vec3(1.24,1.18,1.13),vec3(.51,.61,.76),road);
    let ring=1.-smoothstep(.035,.07,abs(length(p)-2.28));
    return mix(c*blocks*(.84+.32*grain)*(1.-.57*grout),vec3(.66,.44,.18),max(curb,ring));
}

// One quad per elevation. The window head is the union of a rectangle
// with a semicircle. Occupancy belongs to the bay and stays put on reload.
fn city_window(uv:vec2<f32>,aa:f32,stone:vec3<f32>,pigment:vec3<f32>)->vec4<f32>{
    let p=fract(uv)-.5;
    let key=magma_hash(floor(uv)+pigment.rg*87.);
    let arch=max(length(vec2(p.x,max(0.,(p.y-.086)*1.38)))-.245,-p.y-.28);
    let pane=1.-smoothstep(-aa,aa,arch);
    let rim=1.-smoothstep(.043-aa,.057+aa,abs(arch-.02));
    let rail=1.-smoothstep(.012-aa,.021+aa,min(abs(p.x),abs(p.y-.086)));
    let course=1.-smoothstep(.024-aa,.033+aa,abs(p.y+.355));
    let brick=city_joint(uv*vec2(5.,11.),aa*7.)*(1.-smoothstep(.012,.036,aa));
    let trim=max(course,select(0.,rim,arch>0.));
    let wall=mix(stone*(1.-.34*brick),vec3(.63,.49,.34),trim);
    let light=smoothstep(.44,.57,key.x)*(1.-.74*climate.sun.w);
    let glass=mix(vec3(.027,.074,.102)*(1.+p.y),vec3(1.6,.78,.265)*(.72+.48*key.y),light);
    let interior=glass*(.68+.32*smoothstep(-.27,.1,p.y))*(1.-.84*rail);
    return vec4(mix(wall,interior,pane),pane*(.3+.7*light));
}

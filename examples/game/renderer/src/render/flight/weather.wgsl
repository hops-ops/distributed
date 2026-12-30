// Metres in the renderer frame. The aircraft, island, water, lights,
// reflections and instruments sample this one immutable view of the tick.
struct AirframeState {
    site: vec4<f32>,      // centre of gear, course
    engine: vec4<f32>,    // pitch, bank, shaft rate, throttle
    air: vec4<f32>,       // wheel/ground speed, climb rate, deck, canopy
    rotor: vec4<f32>,     // mechanical phase, downwash, flight phase, timer
    systems: vec4<f32>,   // engine speed, damage, contact impulse, stall
    flow: vec4<f32>,      // wind east, south, indicated airspeed, fuel shutoff
}
struct FlightFrame {
    clock: vec4<f32>,     // seconds, reduce motion, player tail number, pilot eye
    waypoint: vec4<f32>,  // east, north, elevation, half strip (+E or -N)
    track: vec4<f32>,     // ground velocity east, north, first visible tree, reserved
    craft: array<AirframeState,4>,
}
@group(1) @binding(0) var<uniform> flight:FlightFrame;
const SUN=vec3(-.716949,.486502,.499304);
const GOLD=vec3(1.,.87,.665);
const TAU_F=6.2831853;
fn spark(p:vec2<f32>)->f32 {
    var h=fract(p.xyx*vec3(.1031,.1030,.0973));
    h+=dot(h,h.yzx+33.33);
    return fract((h.x+h.y)*h.z);
}
fn value2(p:vec2<f32>)->f32 {
    let f=fract(p);
    let w=f*f*(3.-2.*f);
    let a=floor(p);
    return mix(mix(spark(a),spark(a+vec2(1.,0.)),w.x),
               mix(spark(a+vec2(0.,1.)),spark(a+1.),w.x),w.y);
}
fn octave(p:vec2<f32>)->vec2<f32> {
    return vec2(1.64*p.x-1.21*p.y,1.21*p.x+1.64*p.y)+vec2(13.1,19.93);
}
fn billow(p:vec2<f32>)->f32 {
    let a=octave(p);
    let b=octave(a);
    return .53*value2(p)+.267*value2(a)+.135*value2(b)+.068*value2(octave(b));
}
fn turn2(v:vec2<f32>,a:f32)->vec2<f32>{
    let c=cos(a);let s=sin(a);
    return vec2(v.x*c-v.y*s,v.x*s+v.y*c);
}
fn flightNormal(s:VertexOut)->vec3<f32>{
    let n=normalize((transpose(u.view)*vec4(s.normal,0.)).xyz);
    return select(-n,n,dot(n,u.camera.xyz-s.position)>0.);
}
fn sunlit(at:vec3<f32>,normal:vec3<f32>)->f32 {
    var illumination=1.;
    for(var i=0u;i<light_count();i++){
        if u.shadow_params[i].x>0. {
            illumination*=shadow_visibility(i,at,normal);
        }
    }
    return illumination;
}
// Forward scattering gives the mountains a warm edge facing the
// sun. The haze is denser in the straits than above the ridgelines.
fn horizonColor(mu:f32)->vec3<f32>{
    return mix(vec3(.714,.824,.883),vec3(1.031,.824,.599),pow(mu,2.9));
}
fn twilight(ray:vec3<f32>)->vec3<f32>{
    let h=clamp(ray.y,0.,1.);
    let mu=clamp(dot(SUN,ray),0.,1.);
    let blue=mix(vec3(.079,.239,.447),vec3(.284,.589,.785),pow(1.-h,2.1));
    let air=mix(blue,horizonColor(mu),exp(-h*5.53));
    let glow=.191*pow(mu,5.1)+.32*pow(mu,37.);
    return air+GOLD*glow;
}
fn veil(rgb:vec3<f32>,p:vec3<f32>)->vec3<f32>{
    let d=p-u.camera.xyz;
    let r=length(d);
    let ray=d/max(r,.001);
    let mu=clamp(dot(SUN,ray),0.,1.);
    let t=max(r-37.,0.);
    let valley=exp(-max(0.,p.y+.38*u.camera.y)*.0048);
    let blue=mix(vec3(.408,.623,.764),vec3(.956,.752,.586),mu*mu*mu);
    let near=1.-exp(-t*(.000118+.000226*valley));
    let height=max(0.,p.y+u.camera.y);
    let mist=(1.-exp(-t*.00043))*exp(-height*.0118);
    let far=1.-exp(-pow(t/5710.,2.57));
    let haze=mix(blue,horizonColor(mu),.4*mist);
    let air=mix(rgb,haze,near);
    let glow=vec3(1.,.77,.49)*(.18*pow(mu,12.)+.087*pow(mu,54.))*(1.-exp(-r*.018));
    return mix(air,horizonColor(mu),far*.88)+glow;
}
fn stripe(v:f32,width:f32,aa:f32)->f32 {
    return 1.-smoothstep(width-aa,width+aa,abs(v));
}
fn repeatLine(x:f32)->f32 {return abs(fract(x+.5)-.5);}
fn clockTime()->f32 {return flight.clock.x*(1.-flight.clock.y*.89);}

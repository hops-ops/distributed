// Metres in the renderer frame. The aircraft, island, water, lights,
// reflections and instruments sample this one immutable view of the tick.
struct AirframeState {
    site: vec4<f32>,      // centre of gear, course
    engine: vec4<f32>,    // pitch, bank, shaft rate, throttle
    air: vec4<f32>,       // wheel/ground speed, climb rate, deck, canopy
    rotor: vec4<f32>,     // mechanical phase, downwash, flight phase, timer
    systems: vec4<f32>,   // engine speed, damage, contact impulse, stall
    flow: vec4<f32>,      // wind east, south, indicated airspeed, fuel shutoff
    impact: vec4<f32>,    // first contact in scene coordinates, seconds since (-1 until contact)
    stick: vec4<f32>,     // roll, pitch, spar displacement, active tip vortices
}
struct WakeKnot {
    centre: vec4<f32>,    // trailing edge midpoint, pressure
    span: vec4<f32>,      // half-span vector, sample phase at the live knot
}
struct FlightFrame {
    clock: vec4<f32>,     // seconds, reduce motion, player tail number, pilot eye
    waypoint: vec4<f32>,  // east, north, elevation, half strip (+E or -N)
    track: vec4<f32>,     // ground velocity east, north, first visible tree, rain at eye
    light: vec4<f32>,     // local dusk blend and sky illuminance
    showers: array<vec4<f32>,2>, // east, north, east radius, north radius
    craft: array<AirframeState,4>,
    wake: array<WakeKnot,32>, // 16 stations per fixed wing
    pairs: array<vec4<f32>,9>, // static apron lights after the dynamic region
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
// Follow the front of the engine compartment as the wreck slides.
fn engineVent(st:AirframeState,heli:bool)->vec3<f32>{
    let along=select(1.87,-1.13,heli);
    let nose=turn2(vec2(along,0.),st.site.w);
    return st.site.xyz+vec3(nose.x,select(1.16,2.53,heli),-nose.y);
}

fn combustion(st:AirframeState)->f32{
    if st.impact.w<0. || st.impact.y<=-3.92 {return 0.;}
    let t=st.impact.w;
    let heat=smoothstep(.012,.23,t)*(1.-smoothstep(1.12,3.52,t));
    let flutter=.818+.32*value2(vec2(t*14.,st.impact.z));
    return heat*mix(flutter,.94,flight.clock.y);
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
// The last light is down the western channel. Above the horizon
// the glow decays to a pink belt and then to the blue earth shadow.
fn lastLight(d:vec3<f32>)->vec3<f32>{
    let west=clamp(dot(d,vec3(-.992,0.,-.126)),0.,1.);
    let h=max(0.,d.y);
    let air=mix(vec3(.021,.038,.104),vec3(.126,.257,.472),exp(-h*3.21));
    let mist=vec3(.178,.122,.093)+vec3(.616,.172,.014)*west*west*west;
    let ember=vec3(.217,.093,.039)*exp(-98.*(h-.079)*(h-.079));
    return air+ember*(.56+.53*west)+mist*exp(-h*11.);
}
fn twilight(ray:vec3<f32>)->vec3<f32>{
    let h=clamp(ray.y,0.,1.);
    let mu=clamp(dot(SUN,ray),0.,1.);
    let blue=mix(vec3(.079,.239,.447),vec3(.284,.589,.785),pow(1.-h,2.1));
    let air=mix(blue,horizonColor(mu),exp(-h*5.53));
    let glow=.191*pow(mu,5.1)+.32*pow(mu,37.);
    let clear=air+GOLD*glow;
    if flight.light.x==0. {return clear;}
    let lunar=vec3(.295,.4,.535)*(.202*pow(mu,9.)+.354*pow(mu,160.));
    return mix(clear,lastLight(ray)+lunar,flight.light.x);
}
fn rainAt(xy:vec2<f32>)->f32{
    var rain=0.;
    for(var i=0u;i<2u;i++){
        let cell=flight.showers[i];
        let delta=(xy-cell.xy)/cell.zw;
        rain=max(rain,1.-smoothstep(0.,1.,dot(delta,delta)));
    }
    return rain;
}

// Intersect the line of sight with a falling column. Project in the
// ellipse's unit frame and clip the chord to the ground and cloud base.
// A ridge in front stays sharp while the coast behind disappears.
fn rainDepth(ray:vec3<f32>,metres:f32)->f32{
    if metres<42. {return flight.track.w*metres;}
    let origin=u.camera.xz*vec2(1.,-1.);
    let top=select(u.camera.y,782.-u.camera.y,ray.y>0.);
    let distance=min(metres,max(0.,top)/max(.0001,abs(ray.y)));
    var depth=0.;
    for(var i=0u;i<2u;i++){
        let cell=flight.showers[i];
        let delta=(origin-cell.xy)/cell.zw;
        let axis=ray.xz*vec2(1.,-1.)/cell.zw;
        let norm=max(dot(axis,axis),1.e-14);
        let centre=-dot(axis,delta)/norm;
        let offset=delta+axis*centre;
        let disc=1.-dot(offset,offset);
        if disc>0. {
            let halfChord=sqrt(disc/norm);
            let start=max(0.,centre-halfChord);
            let end=min(distance,centre+halfChord);
            let mid=delta+axis*((start+end)*.5);
            let thickness=1.-smoothstep(0.,1.,dot(mid,mid));
            depth+=max(0.,end-start)*thickness*(1.-.37*clamp((end-start)/halfChord,0.,1.));
        }
    }
    return depth;
}

fn rainLight(mu:f32)->vec3<f32>{
    return mix(vec3(.276,.366,.443),vec3(.628,.658,.632),mu*mu*mu)*flight.light.yzw;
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
    var clear=mix(air,horizonColor(mu),far*.88)+glow;
    if flight.light.x>0. {
        let horizon=lastLight(ray);
        let twilightFog=mix(vec3(.083,.136,.241),horizon,.19+.81*far);
        clear=mix(clear,mix(rgb,twilightFog,near+(1.-near)*far),flight.light.x);
    }
    let wet=rainDepth(ray,r);
    return mix(clear,rainLight(mu),1.-exp(-wet*.00182));
}
fn stripe(v:f32,width:f32,aa:f32)->f32 {
    return 1.-smoothstep(width-aa,width+aa,abs(v));
}
fn repeatLine(x:f32)->f32 {return abs(fract(x+.5)-.5);}
fn clockTime()->f32 {return flight.clock.x*(1.-flight.clock.y*.89);}

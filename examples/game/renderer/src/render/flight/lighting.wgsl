// Track a ray in the local frame of the moving craft. Match the scene
// hierarchy (bank, pitch, heading) in reverse order.
fn aircraftFrame(d:vec3<f32>,st:AirframeState)->vec3<f32>{
    let xz=turn2(d.xz,st.site.w);
    let xy=turn2(vec2(xz.x,d.y),-st.engine.x);
    return vec3(xy.x,turn2(vec2(xy.y,xz.y),-st.engine.y));
}

fn rotorCone(st:AirframeState)->f32{
    return .038*st.engine.z+.25*st.engine.w*st.engine.z;
}

// Average the moving shadow over an exposure. The real blades cast
// through the shadow atlas until their speed warrants a swept disc.
fn rotorShade(at:vec3<f32>,sun:vec3<f32>,st:AirframeState)->f32{
    if st.engine.z<.435 || at.y>3.16 || sun.y<.05 {return 1.;}
    let t=(3.16-at.y)/sun.y;
    let ray=at.xz+t*sun.xz+vec2(.18,0.);
    let arm=ray+sun.xz*(rotorCone(st)*length(ray)/(5.19*sun.y));
    let r=length(arm);
    let edge=min(.61,.079+t*.019);
    let disc=(1.-smoothstep(5.19-edge,5.19+edge,r))*smoothstep(.34,.77,r);
    let phase=atan2(arm.y,arm.x+.0001)+st.rotor.x-.4;
    let blades=(1.-flight.clock.y)*pow(max(0.,cos(4.*phase)),2.);
    let contact=1.-smoothstep(10.,31.,t);
    let loss=(.176/max(.94,r)+blades*.062)*contact;
    return 1.-loss*disc;
}

// Soft cut-off at the edge of the cone, inverse-square falloff in
// metres. The reflected pool moves with the nose on approach.
fn landingPool(local:vec3<f32>,heli:bool)->f32{
    let wing=vec3(1.055,2.301,2.37);
    let v=select(vec3(local.xy,abs(local.z))-wing,local-vec3(2.164,.449,0.),heli);
    let fall=select(.154,.23,heli);
    let radial=vec2(v.y+fall*v.x,v.z);
    let sigma=vec2(.132,.179)*max(v.x,0.)+.103;
    let q=radial/sigma;
    let focus=exp(-dot(q,q)*1.5);
    let beam=focus*smoothstep(.05,1.7,v.x);
    return beam*(.192+2.3/(9.+.32*dot(v,v)))*(1.-smoothstep(9.,31.,v.x));
}

// A long lens in the upper jamb. The beam points down the step and
// back into the cabin. The switch follows the door, even before start.
fn stepLight(local:vec3<f32>,heli:bool,open:f32)->f32{
    let lamp=select(vec3(.175,2.096,.347),vec3(.57,2.268,.437),heli);
    let delta=local-lamp;
    let q=delta.xz*vec2(1.,.752)+delta.y*vec2(-.07,.319);
    let fall=dot(q,q)/(.123+.264*delta.y*delta.y);
    let shade=smoothstep(-.05,.186,-delta.y);
    return smoothstep(.012,.344,open)*shade*exp(-1.49*fall)/(1.+.47*delta.y*delta.y);
}

fn airfieldLights(p:vec3<f32>)->vec4<f32>{
    var ember=0.;
    var sun=1.;
    var spill=0.;
    var step=0.;
    for(var i=0u;i<4u;i++){
        let st=flight.craft[i];
        let d=p-st.site.xyz;
        if dot(d,d)>1156. {continue;}
        let heli=(i%2u)==0u;
        if st.rotor.z==6. {
            let v=engineVent(st,heli)-p;
            ember+=combustion(st)*2.8/(1.+dot(v,v));
            continue;
        }
        if st.engine.z<.16 && st.air.w<.01 {continue;}
        let local=aircraftFrame(d,st);
        if st.air.w>.01 {step+=stepLight(local,heli,st.air.w);}
        if heli {sun*=rotorShade(local,aircraftFrame(SUN,st),st);}
        let powered=smoothstep(.16,mix(.53,.238,flight.light.x),st.engine.z);
        spill+=landingPool(local,heli)*powered;
    }
    return vec4(sun,spill,step,ember);
}

// Hangar floodlights. Exact centres shared with the housings, no
// additional shadow passes. Nearly all the coast is outside their reach.
fn apronFlood(p:vec3<f32>,n:vec3<f32>,view:vec3<f32>)->vec3<f32>{
    if p.y>42. {return vec3(0.);}
    var energy=0.;
    let spec=reflect(-view,n);
    for(var i=0u;i<9u;i++){
        let pair=flight.pairs[i];
        let v=pair.xyz-p;
        if dot(v,v)>1900. || v.y< -.37 {continue;}
        let halfSpan=vec3(max(0.,pair.w),0.,max(0.,-pair.w));
        for(var j=0u;j<2u;j++){
            let delta=v+select(-halfSpan,halfSpan,j==1u);
            let sq=max(.01,dot(delta,delta));
            let dir=delta*inverseSqrt(sq);
            let spread=smoothstep(.056,.49,dir.y);
            let diffuse=max(dot(dir,n),0.);
            let glint=pow(max(dot(dir,spec),0.),35.);
            let gain=spread*(1.-smoothstep(303.,993.,sq));
            energy+=gain*(.187+diffuse+glint*2.85)*31./(11.+sq);
        }
    }
    return min(vec3(1.61),vec3(1.,.703,.387)*energy);
}

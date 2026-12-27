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

fn airfieldLights(p:vec3<f32>)->vec2<f32>{
    var sun=1.;
    var spill=0.;
    for(var i=0u;i<4u;i++){
        let st=flight.craft[i];
        let d=p-st.site.xyz;
        if st.engine.z<.16 || dot(d,d)>1156. {continue;}
        let heli=(i%2u)==0u;
        let local=aircraftFrame(d,st);
        if heli {sun*=rotorShade(local,aircraftFrame(SUN,st),st);}
        spill+=landingPool(local,heli)*smoothstep(.16,.53,st.engine.z);
    }
    return vec2(sun,spill);
}

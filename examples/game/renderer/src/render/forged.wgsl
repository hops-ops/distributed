// Iron from the forge that has stood outside for years: fire bowls and the fittings of
// the works. The caller brings ruin/cut.wgsl, stone.wgsl and hewn.wgsl.

// How much of the place is bare metal. Rust, soot and ash are none.
var<private> bare:f32=1.;

// Copper and gold are too colourful for iron, and steel is too bright.
fn is_iron(paint:vec3<f32>)->bool{
    let most=max(paint.r,max(paint.g,paint.b));
    return most<.35 && most-min(paint.r,min(paint.g,paint.b))<.4*most;
}
// `q` is in metres from the middle of the room, `up` how far the face looks up.
fn forged(q:vec3<f32>,up:f32,paint:vec3<f32>,pixel:f32)->Stone{
    let slow=grains(q,.21);
    let spot=speck(q.zxy,.045,pixel);
    let pit=speck(q.yxz,.0062,pixel);
    let run=speck(vec3(q.x,.12*q.y,q.z),.030,pixel);
    // The hammer left one shallow dent beside the other.
    let blow=strewn(q,.050);
    let seen=1.-smoothstep(.3,.9,pixel/.050);
    var color=mix(vec3(.070,.068,.070),vec3(.150,.143,.140),mix(.5,blow.y,seen))*(.70+.60*pit.y);
    // Rain stands on what looks up and runs down the sides.
    let rust=smoothstep(.44,.62,.42*slow.x+.24*spot.x+.18*run.x+.16*pit.x+.08*up);
    color=mix(color,mix(vec3(.105,.046,.023),vec3(.330,.142,.056),.5*pit.x+.5*spot.z),rust);
    let soot=1.-smoothstep(.03,.16,max(paint.r,max(paint.g,paint.b)));
    let ash=smoothstep(.48,.70,.6*spot.y+.4*pit.z)*max(up,0.);
    color=mix(color,mix(vec3(.015,.014,.013)*(.6+.8*pit.y),vec3(.215,.205,.190),.7*ash),soot);
    // Scale is dull. Only where it is rubbed off the metal shows.
    bare=.45*(1.-rust)*(1.-soot);
    let relief=.0022*seen*min(1.,blow.x/.050)+.0005*pit.x*(rust+soot);
    return Stone(color,relief,vec3(0.),vec3(0.),mix(.95,.42+.16*pit.y,(1.-rust)*(1.-soot)));
}

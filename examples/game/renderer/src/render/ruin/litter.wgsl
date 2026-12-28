// Powder on the ground around something broken, as thick as the corners say. It
// is all that its program draws, so that takes little time to compile.
const POWDERS=array<vec3<f32>,16>(
    vec3(.560,.470,.340),vec3(.440,.430,.415),vec3(.420,.300,.180),vec3(.600,.560,.470),
    vec3(.740,.725,.690),vec3(.500,.300,.215),vec3(.480,.470,.445),vec3(.440,.430,.415),
    vec3(.680,.520,.320),vec3(.680,.520,.320),vec3(.790,.780,.750),vec3(.500,.500,.500),
    vec3(.500,.500,.500),vec3(.230,.240,.260),vec3(.500,.300,.215),vec3(.130,.130,.130));
fn rubble(c:Cut,material:i32)->Finish{return finish(c,material);}
fn finish(c:Cut,material:i32)->Finish{
    let q=vec3(c.on,0.);
    let drift=grains(q,.070);
    let fine_=grains(q,.0045);
    let grit=grains(q,.014);
    var color=POWDERS[select(min(c.paint,15),6,c.paint==24)];
    // Half of what a wall of bricks leaves is its mortar.
    if c.paint==14 || c.paint==5 {color=mix(color,vec3(.470,.425,.360),.25+.5*smoothstep(.30,.70,.4*drift.z+.6*grit.z));}
    color*=.66+.22*drift.x+.26*(fine_.x-.5)+.30*(grit.x-.5);
    return Finish(color,.0035*drift.y+.0030*grit.y*fine(c,.012)+.0012*fine_.y*fine(c,.004),vec3(0.),.97,0.);
}
// How much of the ground it hides: a film, then drifts, and grains at its rim.
fn hides(on:vec2<f32>,thick:f32,pixel:f32)->f32{
    let q=vec3(on,0.);
    // It runs out in tongues, not in a ring.
    let drift=grains(q,.45).x*.45+grains(q,.13).x*.35+grains(q,.045).y*.2;
    let grain=mix(grains(q,.0060).z,.5,smoothstep(.002,.008,pixel));
    return .92*smoothstep(.18,.85,thick*(.25+1.4*drift)+.45*(grain-.5)*step(.02,thick))*smoothstep(0.,.12,thick);
}

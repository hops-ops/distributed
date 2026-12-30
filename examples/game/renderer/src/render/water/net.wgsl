// Small waves on the sea: how many of each fill 256 m along both axes.
const LENSES=array(vec2(238.,64.),vec2(81.,302.),vec2(-264.,284.),vec2(374.,292.),vec2(-74.,605.),vec2(-708.,258.));
// They are lenses like the ripples of a brook (fresh.wgsl), and throw a net of light on
// what is so deep: how much brighter it is there, from 0 to about 1.
fn light_net(p:vec2<f32>,deep:f32,pixel:f32,t:f32)->f32 {
    let q=p*.024543693;
    let swell=.5+.25*(sin(dot(q,vec2(31.,47.))+.23*t)+sin(dot(q,vec2(-53.,29.))-.19*t));
    var bend=vec3(0.);
    for(var i=0;i<6;i++) {
        let way=normalize(LENSES[i]);
        let phase=dot(q,LENSES[i])+(3.+.7*f32(i))*(swell-.5)-(1.3+.32*f32(i))*t;
        bend+=sin(phase)*vec3(way*way,way.x*way.y);
    }
    bend*=(.34+.70*swell)*smoothstep(-.06,.28,deep);
    let area=(1.-bend.x)*(1.-bend.y)-bend.z*bend.z;
    // The sun is not a point, the water is not clear, and neither is a pixel.
    let blur=.11+.07*deep+2.*pixel;
    return .34*max(min(1./sqrt(area*area+blur*blur),5.)-.85,0.);
}

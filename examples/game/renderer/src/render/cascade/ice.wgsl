// Ice on still water is clear, and dark as what is below it. Cracks go down into it, snow
// lies on it in drifts. A frozen fall is cloudy and blue. The room's mesh has the outlines.
var<private> face:vec3<f32>;
var<private> rough:f32=.45;
// How much of the clear ice is not under snow, and mirrors.
var<private> gloss:f32=0.;
var<private> relief:f32=0.;
fn ice_hash(p:vec2<f32>)->f32{return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
fn ice_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(mix(ice_hash(i),ice_hash(i+vec2(1.,0.)),h.x),mix(ice_hash(i+vec2(0.,1.)),ice_hash(i+1.),h.x),h.y);
}
fn ice_wrap(p:vec2<f32>,period:vec2<f32>)->vec2<f32>{
    return p-floor(p/period)*period;
}
fn ice_field(p:vec2<f32>,period:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(
        mix(ice_hash(ice_wrap(i,period)),ice_hash(ice_wrap(i+vec2(1.,0.),period)),h.x),
        mix(ice_hash(ice_wrap(i+vec2(0.,1.),period)),ice_hash(ice_wrap(i+1.,period)),h.x),
        h.y
    );
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if uv.x>=1024. {
        let phase=fract(uv.x)*6.283185;
        let t=climate.field.x*2.3+phase;
        let bob=.016*sin(t)+.009*sin(t*.71+phase);
        return p+vec3(.021*sin(t*.55),bob+uv.y*.19*sin(t*.88),.021*cos(t*.67));
    }
    return p;
}
// What the eye sees of cracks between `p` and `p+way`, where the look comes out of the ice below,
// in cells of a jittered grid. Each is a leaning plane down from an edge between two cells. The
// first is how deep that is (1: there is none), the second how far its top is, the third how white
// it is there: it is torn into fibres that run down.
fn crack(p:vec2<f32>,way:vec2<f32>,period:vec2<f32>)->vec3<f32>{
    let corner=floor(p);
    var own=vec2(0.); var at=vec2(9.); var near=81.;
    for(var k=0;k<9;k++){
        let cell=corner+vec2(f32(k%3-1),f32(k/3-1));
        let id=ice_wrap(cell,period);
        let middle=cell+.1+.8*vec2(ice_hash(id),ice_hash(id+vec2(37.,91.)));
        let d=dot(p-middle,p-middle);
        if d<near {near=d;own=cell;at=middle;}
    }
    var hit=vec2(1.,9.);
    var along=vec2(0.);
    for(var k=0;k<25;k++){
        let cell=own+vec2(f32(k%5-2),f32(k/5-2));
        if all(cell==own) {continue;}
        let id=ice_wrap(cell,period);
        // The same from both of its sides. Not all edges have cracked.
        let pair=ice_wrap(own,period)+id;
        let key=ice_hash(pair+vec2(11.,53.));
        if key>.62 {continue;}
        let middle=cell+.1+.8*vec2(ice_hash(id),ice_hash(id+vec2(37.,91.)));
        let to=normalize(middle-at);
        let edge=.5*(middle+at)-p;
        let gap=dot(edge,to);
        hit.y=min(hit.y,gap);
        let lean=(key-.31)*.9*select(-1.,1.,dot(to,vec2(.73,.41))>0.);
        let speed=dot(way,to)-lean*length(way);
        if speed>0. && gap<hit.x*speed {
            hit.x=gap/speed;
            // From the middle of the edge, the same way round from both sides.
            along=vec2(abs(dot(way*hit.x-edge,vec2(-to.y,to.x))),key*97.);
        }
    }
    let fibres=.6*ice_noise(vec2(along.x*26.,hit.x*2.5)+along.y)+.4*ice_noise(vec2(along.x*70.,hit.x*5.)+along.y);
    let ragged=ice_noise(vec2(along.x*7.,along.y));
    let fade=max(0.,1.-hit.x/(.35+.65*ragged));
    return vec3(hit,fade*(.15+1.25*smoothstep(.25,.85,fibres)));
}
fn sheet(s:VertexOut,fine:f32)->vec3<f32>{
    let q=s.uv;
    let eye=normalize(u.camera.xyz-s.position);
    let down=refract(-eye,vec3(0.,1.,0.),1./1.31);
    // Rooms are drawn mirrored.
    let way=vec2(down.x,-down.z)/max(-down.y,.3);
    let near=1.-smoothstep(12.,38.,length(s.view_position));
    // Periodic, so that the pattern goes on into the next room and past 640 metres.
    let cloud=ice_field(q*.25,vec2(160.));
    let swirl=ice_field(q*vec2(1.75,1.25)+vec2(cloud*1.4,-cloud*.78),vec2(1120.,800.));
    let blown=ice_field(q*vec2(.5,1.5)+vec2(swirl*.5,cloud*2.),vec2(320.,960.));
    let crystals=mix(.5,ice_field(q*20.+swirl*.8,vec2(12800.)),near);
    let lumps=ice_field(vec2(q.x+q.y,q.y-q.x)*3.+vec2(swirl,cloud)*2.,vec2(3840.));
    let snow=.44*cloud+.33*blown+.12*swirl+.09*lumps+.02*crystals+.5*deposition(s.position).x;
    let lies=smoothstep(.56,.62,snow);

    let deep=ice_field((q+way*.30)*1.25+vec2(cloud*2.,swirl),vec2(800.));
    var color=mix(vec3(.013,.030,.036),vec3(.050,.115,.130),smoothstep(.40,.95,deep));
    let bend=.35*vec2(swirl,cloud);
    let wide=crack(q/2.5+bend,way*.18,vec2(256.));
    let small=crack(q/.8+bend*2.,way*.14,vec2(800.));
    color=mix(color,vec3(.43,.58,.61),clamp(.85*wide.z,0.,1.));
    color=mix(color,vec3(.36,.49,.52),clamp(.60*small.z*smoothstep(.40,.65,swirl),0.,1.));
    // White where they come to the top.
    let line=min(1.,.012/fine)*clamp(1.5-wide.y*2.5/max(fine,.010),0.,1.);
    color=mix(color,vec3(.66,.79,.83),.75*line);
    // Thin and grey along its edge.
    color=mix(vec3(.10,.15,.16),color,smoothstep(.0,.25,s.color.y));
    gloss=1.-lies;
    rough=mix(.09,.80,lies);
    relief=lies*(.030*smoothstep(.55,.95,snow)+.004*crystals);
    return mix(color,SNOW*(.86+.14*crystals),lies);
}
fn pigment(s:VertexOut,fine:f32)->vec3<f32>{
    if u.custom[1].w>=.5 {
        let q=vec2(s.uv.x*17.,s.uv.y*3.6);
        let grain=ice_noise(q)*0.76+ice_noise(q*2.9)*0.24;
        let fissure=(1.-smoothstep(0.02,0.1,abs(sin(s.uv.x*87.+grain*2.))))*0.25;
        let tint=mix(vec3(0.11,0.39,0.61),vec3(0.73,0.91,0.98),smoothstep(0.08,0.86,grain));
        return tint+.16*smoothstep(.86,.99,grain)-fissure*vec3(.13,.19,.22);
    }
    if s.uv.x>=1024. {
        // Loose chips show cloudy white cores and wet blue cleavage.
        let snow=mix(vec3(.24,.48,.63),vec3(.75,.85,.89),s.color.x);
        let wet=mix(vec3(.095,.29,.39),vec3(.27,.55,.68),s.color.y);
        return mix(snow,wet,select(0.,.72,s.color.z>.5));
    }
    if s.color.z>.5 {return mix(vec3(.030,.11,.14),vec3(.40,.62,.68),s.uv.y);}
    return sheet(s,fine);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let fine=max(length(dpdx(s.uv)),length(dpdy(s.uv)));
    if faded(s) {discard;}
    let color=pigment(s,fine);
    face=stone_face(normalize(s.normal),s.view_position,relief,1.);
    return vec4(color,1.);
}

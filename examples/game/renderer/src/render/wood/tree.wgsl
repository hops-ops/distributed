// A tree: bark by its kind, and leaves that the sun shines through.
var<private> face:vec3<f32>;
var<private> bark:bool;
// The pigment of a leaf without the snow on it, which no light comes through.
var<private> blade:vec3<f32>;
var<private> crown:vec3<f32>;
var<private> snow:f32;
// How a leaf hangs, unlike the others.
var<private> tilt:vec3<f32>;

struct Bark {color:vec3<f32>,relief:f32}
// Bark breaks into plates, cells of a jittered grid: how wide the crack beside this
// place is from here, and the random number of its plate.
fn plates(p:vec3<f32>)->vec2<f32>{
    let corner=floor(p-.5);
    var near=vec2(9.);
    var key=0.;
    for(var k=0;k<8;k++){
        let cell=corner+vec3(f32(k&1),f32((k>>1u)&1),f32(k>>2u));
        let r=stone_cell(cell,4096.);
        let d=length(p-cell-.5-.7*(r-.5));
        if d<near.x {near=vec2(d,near.x);key=r.y;} else {near.y=min(near.y,d);}
    }
    return vec2(near.y-near.x,key);
}
// Ridges as tall as a hand between deep furrows.
fn furrowed(q:vec3<f32>,pigment:vec3<f32>,near:f32)->Bark{
    let lichen=.40*smoothstep(.60,.76,stone_noise(q+5.,60.));
    let mean=mix(pigment*.80,vec3(.42,.45,.36),lichen);
    if near<=0. {return Bark(mean,0.);}
    let grain=stone_noise(q*vec3(1.,.6,1.),3400.);
    let warp=.07*(stone_noise(q*vec3(1.,.5,1.),420.)-.5);
    let plate=plates(vec3(q.x+warp,q.y*.20+.5*warp,q.z-warp)*28.);
    let crest=smoothstep(-.02,.42,plate.x+.34*(grain-.5));
    let color=mean*mix(.30,1.40,crest*(.55+.50*grain))*(.82+.36*plate.y);
    return Bark(mix(mean,color,near),(.016*crest+.005*grain)*near);
}
// Thin scales over one another, `fine` of them to a metre: the finer, the shallower
// the joints.
fn scaly(q:vec3<f32>,pigment:vec3<f32>,near:f32,fine:vec3<f32>)->Bark{
    if near<=0. {return Bark(pigment*.85,0.);}
    let grain=stone_noise(q,2600.);
    let layer=stone_noise(q*vec3(1.,.7,1.)+7.,900.);
    let warp=(1.3*stone_noise(q,420.)-.65)/fine.x;
    let plate=plates(vec3(q.x+warp,q.y+warp,q.z-warp)*fine);
    // Joints are wide in some places and closed in others, and rusty inside.
    let flat_=smoothstep(.0,.02+.20*stone_noise(q+3.,150.),plate.x+.10*(grain-.4));
    let flake=smoothstep(.44,.50,layer)+smoothstep(.62,.66,layer);
    let color=pigment*mix(vec3(.50,.40,.34)*(.4+.02*fine.x),vec3(1.),flat_)*(.56+.20*flake+.30*grain)*(.80+.45*plate.y);
    return Bark(mix(pigment*.85,color,near),(.007*flat_+.002*flake+.002*grain)*near);
}
// White skin with thin dark lines across, black and torn at the foot.
fn papery(q:vec3<f32>,height:f32,pigment:vec3<f32>,near:f32)->Bark{
    let grain=stone_noise(vec3(q.x,q.y*3.,q.z),1600.);
    let line=smoothstep(.70,.76,stone_noise(vec3(q.x,q.y*9.,q.z),380.))*step(.38,stone_noise(q+9.,130.));
    let torn=.62*stone_noise(vec3(q.x,q.y*.45,q.z),260.)+.25*stone_noise(q,700.)+.13*grain;
    let old=smoothstep(.58,.64,torn+.42*exp(-height*1.3));
    let dark=max(line*.7,old);
    let skin=pigment*(.84+.22*grain)*(.86+.28*stone_noise(vec3(q.x,q.y*2.,q.z)+3.,120.));
    return Bark(mix(skin,vec3(.10,.088,.075)*(.45+1.1*grain),dark),(.010*old*torn+.002*grain)*near);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let q=s.local_position;
    let away=length(s.view_position);
    // The wider side of a pixel on the spray.
    let fine=max(length(dpdx(s.uv)),length(dpdy(s.uv)));
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let deposits=deposition(s.position);
    let kind=plant_kind(s.uv);
    bark=s.uv.y<0.;
    blade=vec3(0.);
    crown=vec3(s.local_position.xz-s.uv2,s.local_position.y-s.uv1.x).xzy;
    var color=vec3(0.);
    var relief=0.;
    var cover=1.;
    var inside=0.;
    if bark {
        let height=-1.-s.uv.y;
        let near=1.-smoothstep(9.,30.,away);
        var skin:Bark;
        switch kind {
            case 3: {skin=papery(q,height,s.color.rgb,near);}
            case 6: {skin=scaly(q,mix(s.color.rgb,s.color.rgb*vec3(1.50,1.27,.95),smoothstep(2.5,5.5,height)),near,vec3(12.,4.5,12.));}
            case 7: {skin=scaly(q,s.color.rgb,near,vec3(52.,44.,52.));}
            default: {skin=furrowed(q,s.color.rgb,near);}
        }
        let grain=stone_noise(q*vec3(1.,.4,1.),1700.);
        let damp=stone_noise(q,30.)*.8+.45*exp(-height*1.1)+.42*s.local_normal.y-select(.22,.10,kind==0);
        // None is left on charred bark.
        let moss=smoothstep(.50,.74,damp+.18*(grain-.5))*smoothstep(.03,.08,s.color.g);
        color=mix(skin.color,mix(vec3(.060,.085,.024),vec3(.230,.290,.080),grain),moss*.85);
        relief=skin.relief+.018*moss*grain*near;
    } else {
        // Each distance has leaves of its own size, and one fades into the next.
        let leaf=spray(s.uv,fine*(.85+.3*dither));
        let key=leaf.key;
        inside=leaf.inside;
        // A sheet that is seen from its edge would be a streak.
        let facing=abs(dot(normalize(s.normal),normalize(s.view_position)));
        cover=clamp(leaf.inside/fine+select(.5,.24,bare(kind)),0.,1.)*step(fract(key*7.7)*.35,facing);
        tilt=vec3(fract(key*71.3),fract(key*193.1),fract(key*417.7))-.5;
        // The upper leaves of a tuft are paler, and some turn yellow.
        let green=s.color.rgb*mix(vec3(.45,.46,.42),vec3(1.85,1.75,1.80),leaf.tone);
        color=mix(mix(green,green*vec3(1.3,1.1,.75),smoothstep(.9,1.,leaf.tone)),vec3(.150,.136,.122),leaf.wood);
        blade=color*(1.-leaf.wood);
    }
    // No twig grows into a house.
    if cover<=0. || indoors(s.position)>.5 || dither<sight_mask(vec2(0.),0.,s.view_position) {discard;}
    face=stone_face(normalize(s.normal),s.view_position,relief,1.);
    // The upper edge of a twig, as long as it is wider than a pixel.
    let edge=dot(vec2(dpdx(inside),dpdy(inside)),vec2(dpdx(s.position.y),dpdy(s.position.y)));
    color*=1.-.30*deposits.y*select(.4,1.,bark);
    // Snow lies on the upper sides, in lumps between the leaves.
    snow=deposits.x;
    if bark {
        snow*=smoothstep(.12,.50,s.local_normal.y+.25*(stone_noise(q,260.)-.5));
    } else if bare(kind) {
        snow*=mix(step(edge,0.),.5,smoothstep(.004,.016,fine))*smoothstep(.22,.42,stone_noise(q,120.));
    } else if snow>0. {
        snow*=smoothstep(.30,.85,abs(s.local_normal.y))*select(.2,1.,fragment_front)
            *smoothstep(.62,.95,.7*stone_noise(q,60.)+.7*stone_noise(q,260.));
    }
    blade*=1.-snow;
    return vec4(mix(color,SNOW,snow*.9),cover);
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    result.metalness=0.;
    let side=select(-1.,1.,dot(s.normal,input.normal)>=0.);
    if bark {
        result.normal=face*side;
        result.roughness=.94-.35*deposition(s.position).y;
        return without_sky(s,result,.5);
    }
    // Each leaf hangs a little differently, unless snow covers it, and all of them together look out of
    // their tuft: that is what gives a crown its round billows in the sun.
    let hang=1.2*tilt*(1.-snow);
    // The sun gets a little way into a crown, past some leaves further than past others.
    let past=select(.55,1.3,plant_kind(s.uv)==0)*(1.+1.4*tilt.x)*step(0.,climate.sun.y);
    result.shadow_position+=past*climate.sun.xyz;
    // Rooms are drawn mirrored.
    let outward=normalize((u.model*vec4(crown+vec3(0.,.001,0.),0.)).xyz);
    let round=(u.view*vec4(outward,0.)).xyz;
    let own=normalize(s.normal)*side;
    result.normal=normalize(own*.55+round*select(1.,0.,plant_kind(s.uv)==FERN)+hang);
    result.roughness=.42;
    let n=(transpose(u.view)*vec4(own+hang,0.)).xyz;
    // Sunlight is thrown from leaf to leaf, and comes out on that side of the crown.
    let lump=.5+.5*dot(outward,climate.sun.xyz);
    let beam=climate.solar.rgb*climate.solar.w;
    result.emissive+=blade*(vec3(1.2,1.25,1.)*through_leaf(result.shadow_position,n)
        +vec3(.90,.95,.70)*beam*(.04+.14*lump*lump));
    return without_sky(s,result,.6);
}

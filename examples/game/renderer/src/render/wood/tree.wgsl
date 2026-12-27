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
// Furrows run up the stem and join; plates between them are cracked.
fn furrowed(q:vec3<f32>,pigment:vec3<f32>,near:f32)->Bark{
    let warp=stone_noise(q,40.)-.5;
    let p=vec3(q.x+.10*warp,q.y*.17+.05*warp,q.z-.10*warp);
    let furrow=abs(2.*stone_noise(p,280.)-1.);
    let crack=abs(2.*stone_noise(p*vec3(1.,2.6,1.)+3.7,640.)-1.);
    let grain=stone_noise(p*vec3(1.,.6,1.),1700.);
    let plate=smoothstep(.04,.42,furrow)*(.70+.30*smoothstep(.02,.25,crack));
    let color=pigment*mix(.28,1.40,plate*(.72+.36*grain));
    return Bark(mix(color,vec3(.25,.27,.20),.45*smoothstep(.62,.74,stone_noise(q+5.,60.))*plate),(.050*plate+.010*grain)*near);
}
// Thin scales, that a pine loses higher up.
fn scaly(q:vec3<f32>,pigment:vec3<f32>,near:f32)->Bark{
    let warp=stone_noise(q,90.)-.5;
    let p=vec3(q.x+.05*warp,q.y*.5+.04*warp,q.z-.05*warp);
    let seam=abs(2.*stone_noise(p,420.)-1.);
    let plate=smoothstep(.0,.22,seam);
    let grain=stone_noise(p,1500.);
    let patch_=stone_noise(p+7.,300.);
    return Bark(pigment*mix(.55,1.15,plate*(.62+.50*grain))*(.75+.5*patch_),(.016*plate+.008*grain)*near);
}
// White skin with dark lines across, black and cracked at the foot.
fn papery(q:vec3<f32>,height:f32,pigment:vec3<f32>,near:f32)->Bark{
    let line=stone_noise(vec3(q.x,q.y*7.,q.z),300.);
    let grain=stone_noise(vec3(q.x,q.y*3.,q.z),900.);
    let scar=smoothstep(.66,.74,line)*step(.35,stone_noise(q+9.,120.));
    let old=smoothstep(.45,.62,stone_noise(vec3(q.x,q.y*.4,q.z),110.)+.45*exp(-height*1.1)-.12);
    let dark=max(scar*.75,old);
    return Bark(mix(pigment*(.80+.28*grain),vec3(.045,.038,.032)*(.6+grain),dark),(.012*(1.-dark)+.006*grain)*near);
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
    if bark {
        let height=-1.-s.uv.y;
        let near=1.-smoothstep(9.,30.,away);
        var skin:Bark;
        switch kind {
            case 3: {skin=papery(q,height,s.color.rgb,near);}
            case 6: {skin=scaly(q,mix(s.color.rgb,s.color.rgb*vec3(1.50,1.27,.95),smoothstep(2.5,5.5,height)),near);}
            case 7: {skin=scaly(q,s.color.rgb,near);}
            default: {skin=furrowed(q,s.color.rgb,near);}
        }
        let grain=stone_noise(q*vec3(1.,.4,1.),1700.);
        let damp=stone_noise(q,30.)*.8+.55*exp(-height*.6)+.42*s.local_normal.y-select(.22,.10,kind==0);
        let moss=smoothstep(.50,.74,damp+.18*(grain-.5));
        color=mix(skin.color,mix(vec3(.036,.052,.014),vec3(.120,.160,.042),grain),moss*.85);
        relief=skin.relief+.018*moss*grain*near;
    } else {
        // Each distance has leaves of its own size, and one fades into the next.
        let leaf=spray(s.uv,fine*(.85+.3*dither));
        let key=leaf.key;
        // A sheet that is seen from its edge would be a streak.
        let facing=abs(dot(normalize(s.normal),normalize(s.view_position)));
        cover=clamp(leaf.inside/fine+select(.5,.3,bare(kind)),0.,1.)*step(fract(key*7.7)*.35,facing);
        tilt=vec3(fract(key*71.3),fract(key*193.1),fract(key*417.7))-.5;
        // The upper leaves of a tuft are paler, and some turn yellow.
        let green=s.color.rgb*mix(vec3(.45,.46,.42),vec3(1.85,1.75,1.80),leaf.tone);
        color=mix(mix(green,green*vec3(1.3,1.1,.75),smoothstep(.9,1.,leaf.tone)),vec3(.13,.10,.075),leaf.wood);
        blade=color*(1.-leaf.wood);
    }
    // No twig grows into a house.
    if cover<=0. || indoors(s.position)>.5 || dither<sight_mask(vec2(0.),0.,s.view_position) {discard;}
    face=stone_face(normalize(s.normal),s.view_position,relief,1.);
    let up=smoothstep(.30,.85,s.local_normal.y*select(-1.,1.,s.local_normal.y>0. || bark));
    color*=1.-.30*deposits.y*select(.4,1.,bark);
    // Snow lies on the upper sides, in lumps between the twigs.
    snow=deposits.x*up;
    if snow>0. && !bark {
        snow*=smoothstep(.62,.95,.7*stone_noise(q,60.)+.7*stone_noise(q,260.))*select(.2,1.,fragment_front);
    }
    blade*=1.-snow;
    return vec4(mix(color,vec3(.79,.87,.95),snow*.9),cover);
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

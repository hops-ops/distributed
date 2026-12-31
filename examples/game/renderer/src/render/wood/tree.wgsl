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
// Bark that no longer fits its trunk splits, lengthwise: how far the nearest split beside
// this place is from here, and the random number of its ridge. Ridges above one another
// hang together, so the splits run on, part and meet again.
fn splits(p:vec3<f32>)->vec2<f32>{
    let corner=floor(p-.5);
    var ridges:array<vec4<f32>,8>;
    var own=0;
    var key=0.;
    for(var k=0;k<8;k++){
        let cell=corner+vec3(f32(k&1),f32((k>>1u)&1),f32(k>>2u));
        let r=stone_cell(cell,4096.);
        let to=cell+.5+.7*(r-.5)-p;
        ridges[k]=vec4(to,length(to));
        if ridges[k].w<=ridges[own].w {own=k; key=r.y;}
    }
    var gap=9.;
    for(var k=0;k<8;k++){
        if k==own {continue;}
        let to=ridges[k]-ridges[own];
        gap=min(gap,to.w+smoothstep(.45,.80,abs(to.y)/length(to.xyz)));
    }
    return vec2(gap,key);
}
// Ridges between deep furrows. The oldest splits are the widest, and between them the
// bark has begun to crack again, as MapSynth by oragnes grows it.
fn furrowed(q:vec3<f32>,pigment:vec3<f32>,near:f32)->Bark{
    let lichen=.40*smoothstep(.60,.76,stone_noise(q+5.,60.));
    let mean=mix(pigment*.80,vec3(.42,.45,.36),lichen);
    if near<=0. {return Bark(mean,0.);}
    let grain=stone_noise(q*vec3(1.,.6,1.),3400.);
    let sway=stone_noise(q*vec3(1.,.45,1.),300.)-.5;
    let rag=stone_noise(q*vec3(1.,.5,1.)+3.,1100.)-.5;
    let at=vec3(q.x+.08*sway+.012*rag,q.y*.13,q.z-.08*sway-.012*rag);
    let ridge=splits(at*24.);
    let age=stone_noise(q*vec3(1.,.35,1.)+17.,240.);
    let crest=smoothstep(0.,.10+.38*age,ridge.x+.16*(grain-.5));
    var crack=0.;
    let close=smoothstep(.8,1.,near);
    if close>0. {
        let young=splits(at*vec3(61.,85.,61.)+31.);
        crack=close*(1.-smoothstep(.02,.11,young.x+.12*(grain-.5)));
    }
    let top=crest*(1.-.55*crack);
    let color=mean*mix(vec3(.26,.22,.19),vec3(1.36),top*(.62+.42*grain))*(.88+.24*ridge.y);
    return Bark(mix(mean,color,near),(.020*crest-.005*crack*crest+.004*grain)*near);
}
// The old bark of a pine: long plates with deep cracks between them. Each is made of thin
// layers that have come off to a different depth, like the pieces of a puzzle.
fn plated(q:vec3<f32>,pigment:vec3<f32>,near:f32)->Bark{
    if near<=0. {return Bark(pigment*.62,0.);}
    let grain=stone_noise(q*vec3(1.,.7,1.),4200.);
    let bend=vec3(stone_noise(q,330.),stone_noise(q+3.,330.),stone_noise(q+7.,330.))-.5;
    let rag=stone_noise(q+11.,1500.)-.5;
    let plate=plates(q*vec3(12.,5.,12.)+1.1*bend+.22*rag);
    let crack=smoothstep(.02,.17,plate.x+.10*(grain-.5));
    // The layers step down to the cracks.
    let depth=3.2*min(plate.x,.8)+2.6*stone_noise(q*vec3(1.,.7,1.)+plate.y*9.,520.)+.9*rag+.25*(grain-.5);
    let layer=floor(depth);
    let on=depth-layer;
    let lip=1.-smoothstep(.0,.16,on);
    let own=fract(sin(layer*12.9898+plate.y*78.233)*43758.547);
    // Where a layer came off lately, the bark is still rusty.
    let tone=mix(vec3(.92,.98,1.02),vec3(1.16,1.00,.86),smoothstep(.45,.95,own));
    let color=pigment*mix(vec3(.24,.19,.16),tone*(.62+.60*grain)*(1.-.52*lip)*(.86+.22*on),crack);
    return Bark(mix(pigment*.62,color,near),(.016*crack+.0016*min(depth,5.)*crack+.002*grain)*near);
}
// The old bark of a spruce comes off in thin round scales that lie over one another and
// curl at the rim: grey above, and redder the deeper they lie.
fn flaky(q:vec3<f32>,pigment:vec3<f32>,near:f32)->Bark{
    if near<=0. {return Bark(pigment*.85,0.);}
    let bend=vec3(stone_noise(q,900.),stone_noise(q+3.,900.),stone_noise(q+7.,900.))-.5;
    let p=q*vec3(44.,36.,44.)+1.1*bend;
    // They break off along ragged lines.
    let crumb=stone_noise(q+11.,16000.);
    let rag=.62*(stone_noise(q,5200.)-.5)+.24*(crumb-.5);
    let corner=floor(p-.5);
    // How far inside of each scale this is, and how high that lies.
    var scales:array<vec2<f32>,8>;
    var top=vec2(.3,0.);
    for(var k=0;k<8;k++){
        let one=corner+vec3(f32(k&1),f32((k>>1u)&1),f32(k>>2u));
        let r=stone_cell(one,4096.);
        // None reaches further than the cells that are looked at.
        let away=abs(p-one-.5);
        scales[k]=vec2(min(.70+.30*r.x+rag*(.6+.8*r.z)-length(p-one-.5-.6*(r-.5)),1.-max(away.x,max(away.y,away.z))),r.y);
        if scales[k].x>0. && r.y>top.y {top=scales[k];}
    }
    var gap=1.;
    for(var k=0;k<8;k++){if scales[k].y>top.y {gap=min(gap,-scales[k].x);}}
    // Each has thin layers of its own.
    let layer=stone_noise(q*vec3(1.,.6,1.)+top.y*9.,3600.);
    let step_=smoothstep(.52,.56,layer);
    let shade=1.-.70*exp(-gap*7.);
    let rim=smoothstep(.10,.0,top.x);
    let deep=smoothstep(.60,.05,top.y+.35*(layer-.5));
    let color=mix(pigment*mix(1.05,1.30,step_),pigment*vec3(1.00,.74,.56),deep)
        *(.55+.65*crumb)*(1.+.18*rim)*shade*(.72+.50*stone_noise(q,340.));
    return Bark(mix(pigment*.85,color,near),(.009*top.y+.002*step_+.002*rim+.003*crumb)*near);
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
// The way on the chart in which something grows, and how fast.
fn uphill(v:f32,uv:vec2<f32>)->vec2<f32>{
    let x=dpdx(uv); let y=dpdy(uv);
    let g=vec2(dpdx(v),dpdy(v));
    let det=x.x*y.y-x.y*y.x;
    return vec2(g.x*y.y-g.y*x.y,g.y*x.x-g.x*y.x)/select(det,1.e-9,abs(det)<1.e-9);
}
// So much snow is still on a conifer here. What slides off a bough strips the ones below it
// as well, the less the deeper.
fn laden(q:vec3<f32>)->f32{
    var left=1.;
    for(var k=2;k<FALLS && u.custom[k].w>0.;k+=2){
        let at=beside(q,k);
        let below=max(-at.z,0.);
        let since=u.custom[k].w-.5*abs(at.x-.75)-.35*sqrt(below);
        left*=1.-u.custom[k+1].w*smoothstep(0.,.15,since)*(1.-smoothstep(.8,1.3,at.y))
            *(1.-smoothstep(.25,.45,at.z))*(1.-smoothstep(.4,3.2,below));
    }
    return left;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let pigment=shadow_payload(s).xyz;
    let q=s.local_position;
    let away=length(s.view_position);
    // The wider side of a pixel on the spray.
    let kind=plant_kind(s.uv);
    let chart=vec2(select(1.,FROND,kind==FERN),1.);
    let steps=vec2(length(dpdx(s.uv)*chart),length(dpdy(s.uv)*chart));
    let fine=max(steps.x,steps.y);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    var deposits=deposition(s.position);
    bark=s.uv.y<0.;
    blade=vec3(0.);
    crown=vec3(s.local_position.xz-s.uv2,s.local_position.y-s.uv1.x).xzy;
    var color=vec3(0.);
    var relief=0.;
    var cover=1.;
    var inside=0.;
    // Which way up is on the spray, how much of its upper side the eye sees, and the snow
    // that lies on its boughs.
    let up=normalize(uphill(s.position.y,s.uv)+vec2(0.,1.e-6));
    let card=cross(dpdx(s.position),dpdy(s.position));
    let over=card.y*sign(dot(card,u.camera.xyz-s.position))/max(length(card),1.e-12);
    var pad=0.;
    if bark {
        let height=-1.-s.uv.y;
        let near=1.-smoothstep(9.,30.,away);
        var skin:Bark;
        switch kind {
            case 3: {skin=papery(q,height,pigment,near);}
            case 6: {
                // High up it is thin, orange, and peels like paper.
                let young=smoothstep(.42,.58,(height-1.5)*.18+.7*(stone_noise(q,90.)-.5)+.2*(stone_noise(q,900.)-.5));
                if young<1. {skin=plated(q,pigment,near);}
                if young>0. {
                    let thin=flaky(q*vec3(.62,.40,.62),pigment*vec3(1.42,1.12,.82),near);
                    skin=Bark(mix(skin.color,thin.color,young),mix(skin.relief,thin.relief,young));
                }
            }
            case 7: {skin=flaky(q,pigment,near);}
            default: {skin=furrowed(q,pigment,near);}
        }
        let grain=stone_noise(q*vec3(1.,.4,1.),1700.);
        let damp=stone_noise(q,30.)*.8+.45*exp(-height*1.1)+.42*s.local_normal.y-select(.22,.10,kind==0);
        // None is left on charred bark.
        let moss=smoothstep(.50,.74,damp+.18*(grain-.5))*smoothstep(.03,.08,pigment.g);
        // Cork is made of fibres. The white skin of a birch is smooth.
        let fibre=(stone_noise(q*vec3(1.,.4,1.),9000.)-.5)*(1.-smoothstep(1.5,4.5,away))*select(1.,.2,kind==3 || kind==7);
        color=mix(skin.color*(1.+.9*fibre),mix(vec3(.060,.085,.024),vec3(.230,.290,.080),grain),moss*.85);
        relief=skin.relief+.018*moss*grain*near+.003*fibre;
    } else {
        // Each distance has leaves of its own size, and one fades into the next.
        // Snow makes twigs thicker, on their upper side.
        if bare(kind) {load=.004*smoothstep(0.,.3,deposits.x);}
        let leaf=spray(s.uv-up*load,select(fine*(.85+.3*dither),sqrt(steps.x*steps.y),bare(kind)));
        let key=leaf.key;
        inside=leaf.inside;
        // A sheet that is seen from its edge would be a streak.
        let facing=abs(dot(normalize(s.normal),normalize(s.view_position)));
        cover=clamp(leaf.inside/fine+.5,0.,1.)*step(fract(key*7.7)*.35,facing);
        // On a conifer it bends the boughs down under thick pads, out of which some
        // needles look at the rim. On ivy, which stands upright, none stays.
        if deposits.x>0. && !bare(kind) && kind!=CREEPER {
            deposits.x*=laden(q);
            let lump=.62*stone_noise(q,95.)+.38*stone_noise(q,330.)+.45*(over-.6)-.10*leaf.tone;
            pad=smoothstep(.50,.54,(lump+.04)*min(1.,2.*deposits.x))*step(0.,over);
            relief=.10*smoothstep(.50,.95,lump);
            if kind!=FERN {cover=max(cover,clamp((inside+.06*pad)/fine+.5,0.,1.));}
        }
        tilt=vec3(fract(key*71.3),fract(key*193.1),fract(key*417.7))-.5;
        // The upper leaves of a tuft are paler, and some turn yellow.
        let green=pigment*mix(vec3(.45,.46,.42),vec3(1.85,1.75,1.80),leaf.tone);
        color=mix(mix(green,green*vec3(1.3,1.1,.75),smoothstep(.9,1.,leaf.tone)),vec3(.128,.121,.112),leaf.wood);
        // A twig is round: its sunny side shows from behind the sheet too.
        // Behind ivy there is a stem.
        blade=color*(1.-.6*leaf.wood)*select(1.,.25,kind==CREEPER);
    }
    let rise=dot(uphill(inside,s.uv),up);
    // No twig grows into a house.
    if cover<=0. || indoors(s.position)>.5 || dither<sight_mask(vec2(0.),0.,s) {discard;}
    face=stone_face(normalize(s.normal),s.view_position,relief,1.);
    color*=1.-.30*deposits.y*select(.4,1.,bark);
    // Snow lies on the upper sides, in lumps between the leaves.
    snow=deposits.x;
    if bark {
        snow*=smoothstep(.28,.42,s.local_normal.y+.35*(stone_noise(q,260.)-.5));
    } else if bare(kind) {
        // On a twig it lies on the upper side, unless that stands upright. From afar both
        // sides are in one pixel: there some twigs are whiter than others, or all would be grey.
        let lies=smoothstep(.2,.5,abs(rise))*(1.-step(0.,rise)*step(inside,.013));
        let lumps=mix(.32,1.,smoothstep(.36,.54,.5*stone_noise(q,210.)+.5*stone_noise(q,560.)));
        snow=smoothstep(0.,.3,snow)*mix(lies,lumps,smoothstep(.008,.03,fine));
    } else {
        snow=pad;
    }
    // Leaves that lie under snow in part are wet and dark.
    blade*=(1.-snow)*(1.-.75*smoothstep(0.,.4,deposits.x));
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
    let kind=plant_kind(s.uv);
    let past=select(select(.55,1.3,kind==0),.08,kind==CREEPER)*(1.+1.4*tilt.x)*step(0.,climate.sun.y);
    result.shadow_position+=past*climate.sun.xyz;
    // Rooms are drawn mirrored.
    let outward=normalize((u.model*vec4(crown+vec3(0.,.001,0.),0.)).xyz);
    let round=(u.view*vec4(outward,0.)).xyz;
    let own=normalize(s.normal)*side;
    result.normal=normalize(own*.55+round*select(1.,0.,kind>=FERN)+hang);
    // The sky lights the snow on a bough or a twig, whichever way that hangs.
    result.normal=normalize(mix(result.normal,.7*face*side+(u.view*vec4(0.,1.,0.,0.)).xyz,snow));
    result.roughness=.42;
    let n=(transpose(u.view)*vec4(own+hang,0.)).xyz;
    // Sunlight is thrown from leaf to leaf, and comes out on that side of the crown.
    let lump=.5+.5*dot(outward,climate.sun.xyz);
    let beam=climate.solar.rgb*climate.solar.w*below_clouds(s.position);
    result.emissive+=blade*(vec3(1.2,1.25,1.)*through_leaf(result.shadow_position,n)
        +vec3(.90,.95,.70)*beam*(.04+.14*lump*lump));
    return filtered_sky(s,result,.6,select(0.,.28,any(blade>vec3(0.))));
}

// Marble that has stood in the rain, and granite that was sawn and polished.
fn polished(c:Cut,kind:i32)->Finish{
    if kind==7 {return worktop(c);}
    let q=c.own;
    let old=1.-c.fresh;
    let out=1.-c.inside;
    // All stones of a statue are of the same white block.
    let white=c.paint==1;
    let r=select(fract(c.tone*vec4(5.1,9.7,13.3,31.7)),vec4(.35,.5,.2,.9),white);
    let broad=grains(q,.34);
    let lump=grains(q.yzx,.060);
    let dent=grains(q.zxy,.012);
    let sugar=grains(q,.0024);
    let flake=smoothstep(.64,.84,lump.x)*.016*r.z;
    let joint=mortar(c,.0020+.0016*(dent.x-.4)*fine(c,.012)+flake,.007,mix(.004,.014,r.x));

    // Honey, as iron in it rusts, and white where it is still pure.
    var color=mix(vec3(.665,.590,.505),vec3(.700,.650,.595),.7*r.x+.3*broad.x);
    color*=mix(.84,1.05,r.w);
    // Mica lies in nearly level sheets, some of them bent a little. Few of the
    // veins are wider than a line.
    let lie=c.high+.10*(broad.y-.5)+.018*(lump.y-.5)+.22*(r.y-.5)*(q.x+q.y)+3.*c.tone;
    let sheet=grains(vec3(q.x*.10,lie,q.z*.10),.034);
    let layer=lie/.090+.5*sheet.y;
    let own=roll(vec3(floor(layer),floor(c.tone*991.),2.));
    let vein=covers(c,abs(fract(layer)-.5)*.090,.0004+.0022*own.x*sheet.z)*step(.45,own.y)*smoothstep(.35,.65,broad.z);
    color*=(.94+.12*sheet.z)*(.93+.14*detail(c,vec3(q.x*.05,lie,q.z*.05),.007).x);
    color=mix(color,vec3(.470,.460,.420),(.18*smoothstep(.55,.90,sheet.x)*own.z+.50*vein)*select(1.,.12,white));
    if white {color=mix(color,vec3(.800,.735,.625)*(.86+.22*lump.x),.75);}

    // Rain runs on over the joints, and so do its stains: they follow the place
    // in the building. Only what fell keeps its own.
    let fell=abs(c.place.y-c.level)>.06;
    let at=select(vec3(c.place.x,c.high,c.place.z)+.03*r.xyz,q,fell);
    let down=select(vec3(0.,1.,0.),c.rise,fell);
    let zone=grains(at*(1.-.5*down),.95);
    let run=detail(c,at*(1.-.90*down),.060);
    let scale=grains(at*(1.-.55*down),.17);
    let ragged=.46*scale.x+.24*lump.z+.18*mix(.5,dent.x,fine(c,.012))+.12*mix(.5,sugar.y,fine(c,.0024));
    // A thin skin as golden as honey grew on it. It comes off in scales, and the
    // stone below is pale. Few of them hold the rust of iron.
    let skin=smoothstep(-.06,.12,ragged-mix(.58,.30,zone.y))*out*old;
    color=mix(color,color*vec3(.94,.82,.68),(.45+.40*scale.y)*skin);
    // That runs down with the rain, in streaks as wide as a hand.
    let streak=grains(at*(1.-.93*down),.085);
    let rust=smoothstep(.0,.16,.55*streak.x+.25*scale.x+.20*lump.z-mix(.72,.48,smoothstep(.40,.75,zone.z)))*skin;
    color=mix(color,color*vec3(.95,.66,.40),(.25+.45*streak.z)*rust);
    // Where no rain gets, soot and gypsum made a dark crust: under a ledge, and
    // in runs down some of the faces.
    let under=1.-smoothstep(-.50,-.10,c.up);
    let runs=smoothstep(.55,.78,zone.x)*smoothstep(.42,.66,.6*run.x+.4*scale.y);
    let crust=smoothstep(0.,.12,ragged-mix(.80,.46,max(.85*under*(.4+zone.y),runs)))*step(.0001,c.below+under)*out*old;
    color=mix(color,color*vec3(.44,.45,.47),(.40+.45*dent.y)*crust);
    // The eaves keep the rain off all that is above the columns, 5.6 m up: it is grey.
    let eaves=smoothstep(5.60,5.75,c.high)*(1.-smoothstep(.2,.6,c.up))*out*old;
    let soot=smoothstep(.28,.72,.45*streak.y+.30*scale.y+.25*mix(.5,run.y,fine(c,.060)));
    color=mix(color,dot(color,vec3(.24,.68,.08))*vec3(.52,.49,.46),eaves*(.15+.55*soot));
    // The paint of something round is how many flutes run up it, as many on each
    // quarter. Dirt stays in their hollows.
    if c.paint>=4 && c.below>0. {
        let around=abs(c.q*(1.-c.rise));
        let least=around.x+around.y+around.z-max(around.x,max(around.y,around.z));
        let flute=fract((.5+.6366*asin(least/length(around)))*f32(c.paint/4));
        let hollow=4.*flute*(1.-flute);
        color*=1.-.34*hollow*hollow*(.65+.35*lump.z)*old;
    }
    // And in the folds of a robe.
    color=mix(color,color*vec3(.62,.50,.36),.7*smoothstep(.05,.75,hollow+.35*(lump.z-.5))*old);
    // A scroll winds down from its top around an eye, between raised rims. It is
    // 230 mm wide.
    var wound=0.;
    if c.paint==2 && c.face==0 {
        let far=length(c.on)/.115;
        let turn=fract(log(far)/log(.6)+atan2(c.on.y,c.on.x)/6.2832+.25);
        let across=max(turn-.24,0.)/.76;
        wound=4.*across*(1.-across)*smoothstep(.17,.21,far)*(1.-smoothstep(.88,.94,far))*old;
        color*=1.-.30*wound;
        hollow=max(hollow,.35*wound);
    }
    // It lets a little light through, most of it at an edge.
    color*=1.+.10*(1.-smoothstep(0.,.03,joint.edge))*old;

    // The rain took its polish, grain by grain, and opened pits.
    let open=max(out,select(0.,.9,white));
    let hole=pocks(c,q,.045,.5*smoothstep(.45,.75,lump.z))*open;
    color*=(1.+.16*(sugar.x-.5)*fine(c,.003))*(.93+.14*lump.y)*(1.-min(.35,60.*hole));
    var relief=.0014*broad.x+.0013*lump.y+.0009*dent.y*open*fine(c,.013)+.0003*sugar.x*open*fine(c,.003)-.6*hole-.014*wound*fine(c,.010);
    color=mix(color,vec3(.160,.145,.120),.75*joint.fill*old);
    relief+=joint.relief*old;
    // It breaks in a few wide curves, and each is as matt as sugar.
    var tilt=vec3(0.);
    if c.fresh>0. {
        let scar=scars(c,q+.040*(lump-.5),.150);
        color=mix(color,vec3(.640,.632,.610)*(.74+.52*sugar.x)*(.86+.14*scar.ridge+.14*scar.tone),.92*c.fresh);
        relief=mix(relief,2.*scar.relief+.0003*sugar.x,c.fresh);
        tilt=.55*scar.tilt*c.fresh;
    }
    return Finish(color,relief,tilt,mix(mix(.52,.70,out),1.,c.fresh),0.);
}
// The two crystals closest to a place, and how much of the pixel is the first.
struct Crystals {one:vec3<f32>,two:vec3<f32>,share:f32};
fn crystals(c:Cut,q:vec3<f32>,size:f32)->Crystals{
    let p=q/size;
    let base=floor(p-.5);
    var near=vec2(9.);
    var one=vec3(0.); var two=vec3(0.);
    for(var k=0;k<8;k++){
        let i=base+vec3(f32(k&1),f32((k>>1)&1),f32(k>>2));
        let r=roll(i);
        let far=length(p-i-.1-.8*r);
        if far<near.x {near=vec2(far,near.x); two=one; one=r;}
        else if far<near.y {near.y=far; two=r;}
    }
    return Crystals(one,two,.5+.5*smoothstep(0.,1.,(near.y-near.x)*size/c.pixel));
}
// Black mica, dark red garnet or grey quartz, and whether there is any.
fn mineral(r:vec3<f32>,often:f32)->vec4<f32>{
    let color=mix(mix(vec3(.045,.040,.037),vec3(.330,.285,.240),r.y*r.y),vec3(.150,.062,.045),step(.86,r.z));
    return vec4(color,step(r.x,often));
}
fn worktop(c:Cut)->Finish{
    let q=c.own;
    let flow=grains(q*vec3(1.,1.6,1.),.13);
    let lump=grains(q.yzx,.016);
    let dent=detail(c,q.zxy,.0060);
    let grit=detail(c,q,.0020);
    // Large pale feldspar that grew into each other, with glassy quartz and a
    // little rust between.
    var color=mix(vec3(.500,.450,.370),vec3(.690,.665,.600),smoothstep(.25,.75,.35*lump.x+.40*dent.x+.25*grit.x));
    let quartz=smoothstep(.50,.72,.30*lump.y+.50*dent.y+.20*grit.y);
    color=mix(color,vec3(.400,.380,.340)*(.85+.30*grit.z),.75*quartz);
    let rust=1.-smoothstep(.0,.055,abs(.6*lump.x+.4*dent.z-.5));
    color=mix(color,vec3(.400,.235,.150),.55*rust*smoothstep(.45,.65,flow.y)*fine(c,.012));
    // Mica and other dark grains gathered in clouds, drawn out one way.
    let cloud=smoothstep(.40,.66,.50*flow.x+.50*lump.z);
    let speck=crystals(c,(q+.0024*(dent-.5)+.0016*(grit-.5))*vec3(.6,1.,1.),.0033);
    let dark=mix(mineral(speck.two,.06+.30*cloud),mineral(speck.one,.06+.30*cloud),speck.share);
    let shown=fine(c,.0048);
    color=mix(color,dark.rgb,mix(.06+.30*cloud,dark.a,shown));
    color*=.92+.16*grit.x;
    let rough_=vec3(.440,.420,.390)*(.7+.6*grit.y);
    color=mix(color,rough_*(.5+color),c.fresh);
    return Finish(color,.005*c.fresh*dent.x,vec3(0.),mix(.07,.85,c.fresh),0.);
}

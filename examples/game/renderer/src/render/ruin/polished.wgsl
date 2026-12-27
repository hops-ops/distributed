// Marble that has stood in the rain, and granite that was sawn and polished.
fn polished(c:Cut,kind:i32)->Finish{
    if kind==7 {return worktop(c);}
    let q=c.own;
    let old=1.-c.fresh;
    let out=1.-c.inside;
    let r=fract(c.tone*vec4(5.1,9.7,13.3,31.7));
    let broad=grains(q,.34);
    let lump=grains(q.yzx,.060);
    let dent=grains(q.zxy,.012);
    let sugar=grains(q,.0024);
    let flake=smoothstep(.64,.84,lump.x)*.016*r.z;
    let joint=mortar(c,.0012+.0016*(dent.x-.4)*fine(c,.012)+flake,.007,mix(.004,.014,r.x));

    // Cream, as iron in it rusts, and grey where it is still pure.
    var color=mix(vec3(.620,.585,.515),vec3(.640,.628,.600),.5*r.x+.5*broad.x);
    color*=mix(.86,1.08,r.w);
    // Mica lies in nearly level sheets, some of them bent a little. Few of the
    // veins are wider than a line.
    let lie=c.high+.10*(broad.y-.5)+.018*(lump.y-.5)+.22*(r.y-.5)*(q.x+q.y)+3.*c.tone;
    let sheet=grains(vec3(q.x*.10,lie,q.z*.10),.034);
    let layer=lie/.090+.5*sheet.y;
    let own=roll(vec3(floor(layer),floor(c.tone*991.),2.));
    let vein=covers(c,abs(fract(layer)-.5)*.090,.0004+.0022*own.x*sheet.z)*step(.45,own.y)*smoothstep(.35,.65,broad.z);
    color*=.94+.12*sheet.z;
    color=mix(color,vec3(.400,.405,.395),.45*smoothstep(.55,.90,sheet.x)*own.z+.50*vein);

    // Rust, soot and clean runs, one beside the other.
    let run=grains(c.place*vec3(1.,.06,1.),.045);
    let dirt=smoothstep(.46,.76,.6*grains(c.place*vec3(1.,.55,1.),1.9).x+.4*run.z)*out*(1.-c.up);
    color=mix(color,color*vec3(.95,.87,.74),.7*out*smoothstep(.45,.80,.6*broad.y+.4*run.y));
    // Where no rain gets, soot and gypsum grew to a crust, and it flakes off.
    let flaked=smoothstep(.46,.60,.50*run.x+.20*lump.z+.18*dent.x+.12*sugar.y);
    color=mix(color,color*vec3(.80,.69,.55),.55*flaked*smoothstep(.45,.75,broad.z)*out*old);
    color=mix(color,vec3(.150,.132,.110),.85*flaked*smoothstep(.35,.95,dirt)*(.55+.45*dent.y)*old);
    // It lets a little light through, most of it at an edge.
    color*=1.+.10*(1.-smoothstep(0.,.03,joint.edge))*old;

    // The rain took its polish, grain by grain, and opened pits.
    let hole=pocks(c,q,.045,.5*smoothstep(.45,.75,lump.z))*out;
    color*=(1.+.16*(sugar.x-.5)*fine(c,.003))*(.93+.14*lump.y)*(1.-min(.35,60.*hole));
    var relief=.0030*broad.x+.0022*lump.y+.0009*dent.y*out*fine(c,.013)+.0003*sugar.x*out*fine(c,.003)-.6*hole;
    color=mix(color,vec3(.160,.145,.120),.75*joint.fill*old);
    relief+=joint.relief*old;
    color=mix(color,vec3(.690,.680,.655)*(.80+.40*sugar.x),.92*c.fresh);
    relief+=c.fresh*(.010*lump.x+.0028*dent.x+.0006*sugar.x);
    return Finish(color,relief,vec3(0.),mix(mix(.30,.66,out),.78,c.fresh),0.);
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
    let color=mix(mix(vec3(.045,.040,.037),vec3(.190,.165,.145),r.y),vec3(.150,.062,.045),step(.86,r.z));
    return vec4(color,step(r.x,often));
}
fn worktop(c:Cut)->Finish{
    let q=c.own;
    let flow=grains(q*vec3(1.,1.6,1.),.13);
    let lump=grains(q.yzx,.022);
    let dent=detail(c,q.zxy,.0085);
    let grit=detail(c,q,.0026);
    // Large pale feldspar that grew into each other, with glassy quartz and a
    // little rust between.
    var color=mix(vec3(.500,.450,.370),vec3(.690,.665,.600),smoothstep(.25,.75,.35*lump.x+.40*dent.x+.25*grit.x));
    let quartz=smoothstep(.50,.72,.30*lump.y+.50*dent.y+.20*grit.y);
    color=mix(color,vec3(.400,.380,.340)*(.85+.30*grit.z),.75*quartz);
    let rust=1.-smoothstep(.0,.055,abs(.6*lump.x+.4*dent.z-.5));
    color=mix(color,vec3(.400,.235,.150),.55*rust*smoothstep(.45,.65,flow.y));
    // Mica and other dark grains gathered in clouds.
    let cloud=smoothstep(.40,.72,.65*flow.x+.35*lump.z);
    let speck=crystals(c,q+.0015*(dent-.5),.0040);
    let dark=mix(mineral(speck.two,.09+.22*cloud),mineral(speck.one,.09+.22*cloud),speck.share);
    let shown=fine(c,.0055);
    color=mix(color,dark.rgb,mix(.09+.22*cloud,dark.a,shown));
    color*=.92+.16*grit.x;
    let rough_=vec3(.440,.420,.390)*(.7+.6*grit.y);
    color=mix(color,rough_*(.5+color),c.fresh);
    return Finish(color,.005*c.fresh*dent.x,vec3(0.),mix(.07,.85,c.fresh),0.);
}

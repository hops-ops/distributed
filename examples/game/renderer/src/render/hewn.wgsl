// Squared stone of the walls, gates and monuments that a room is born with. Each
// block brings its own tone and has its joints in the mesh. The caller brings
// ruin/cut.wgsl and stone.wgsl.

// Grains of a size (m), as long as the pixels are finer.
fn speck(q:vec3<f32>,size:f32,pixel:f32)->vec3<f32>{
    let there=1.-smoothstep(.3,.9,pixel/size);
    if there<=0. {return vec3(.5);}
    return mix(vec3(.5),grains(q,size),there);
}
// `q` is in metres from the middle of the room, `up` how far the face looks up.
fn hewn(q:vec3<f32>,up:f32,paint:vec3<f32>,region:i32,pixel:f32)->Stone{
    let zone=grains(q,2.6);
    let broad=grains(q,.31);
    let lump=speck(q,.060,pixel);
    let dent=speck(q.zxy,.016,pixel);
    let grit=speck(q.yxz,.0055,pixel);
    let sand=speck(q,.0024,pixel);
    // Granite of the highlands, sandstone of the steppe, limestone elsewhere.
    var color=mix(vec3(.445,.410,.335),vec3(.515,.495,.440),zone.x);
    if region==0 {color=mix(vec3(.300,.285,.260),vec3(.355,.352,.342),zone.x);}
    if region==1 {color=mix(vec3(.430,.335,.225),vec3(.470,.400,.300),zone.x);}
    if region==2 {color=mix(vec3(.350,.340,.285),vec3(.430,.420,.370),zone.x);}
    let tone=dot(paint,vec3(.2126,.7152,.0722));
    color=mix(color,.62*paint/max(tone,.05)*dot(color,vec3(.2126,.7152,.0722)),.22)*clamp(1.08+1.1*(tone/.70-1.),.62,1.35);
    // The beds in which it was laid down.
    let bed=speck(vec3(q.x*.08,q.y+.05*broad.x,q.z*.08),.020,pixel);
    color*=1.+.20*(bed.x-.5)*f32(region!=0);
    color*=(.80+.40*broad.x)*(.84+.32*lump.y)*(.86+.28*dent.y)*(.82+.36*grit.y)*(1.+.40*(sand.x-.5));
    // Rust out of the stone, and stretches that went grey.
    color=mix(color,color*vec3(1.12,.95,.76),smoothstep(.50,.80,zone.y));
    var relief=.0060*broad.z+.0050*lump.x+.0024*dent.z+.0016*grit.x+.0005*sand.x;
    // Where softer grains fell out.
    let hole=smoothstep(.70,.82,dent.x)*smoothstep(.45,.75,lump.z);
    color*=1.-.40*hole;
    relief-=.0040*hole;
    // Rain runs down in streaks, dark with algae, and splashes earth at the foot.
    let wall=1.-smoothstep(.30,.75,abs(up));
    let bend=.12*(broad-.5);
    let run=grains(vec3(q.x,.05*q.y,q.z)+bend,.17);
    let long=grains(vec3(q.x,.10*q.y,q.z)-bend,.75);
    let algae=wall*smoothstep(.60,.95,.50*run.x+.45*long.y+.20*lump.y+.10*dent.x);
    color=mix(color,vec3(.075,.072,.060)*(.7+.9*dent.y),.72*algae);
    let foot=exp(-3.2*max(q.y,0.))*wall;
    color=mix(color,color*vec3(.60,.52,.40),.75*foot*(.5+broad.y));
    // Crusts of lichen, the largest as wide as a hand.
    let ragged=.30*(lump.z-.5)+.22*(dent.z-.5)+.12*(grit.z-.5);
    let spot=strewn(q,.115);
    let size=.05+.44*spot.y*spot.y*spot.y;
    let soft=.05+.5*pixel/.115;
    // They crowd in some places and are missing in others.
    let crowd=smoothstep(.40,.72,.6*zone.z+.4*broad.x)+.15*up;
    let crust=step(spot.w,crowd)*(1.-smoothstep(size-soft,size+soft,spot.x/.115+1.3*ragged))
        *smoothstep(.20,.60,.6*grit.z+.4*dent.x);
    var pale=mix(vec3(.350,.360,.310),vec3(.580,.580,.530),.5*lump.x+.5*grit.x);
    pale=mix(pale,vec3(.400,.330,.095),step(.84,spot.z));
    color=mix(color,pale,.62*crust);
    relief+=.0010*crust;
    // Moss on what is damp: the foot, ledges, and more of it in a forest.
    let damp=.52*broad.y+.30*lump.y+.16*dent.y+.26*foot+.20*smoothstep(.5,.9,up)+.07*f32(region==2);
    let moss=smoothstep(.69,.88,damp);
    color=mix(color,mix(vec3(.055,.078,.020),vec3(.165,.210,.060),.5*dent.x+.5*grit.x),.88*moss);
    relief+=.010*moss*(.6+.8*dent.y);
    return Stone(color,relief,vec3(0.),vec3(0.),mix(.92,.97,moss));
}

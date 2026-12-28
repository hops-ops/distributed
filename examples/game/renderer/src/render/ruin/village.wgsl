// What only the houses of a village have: canvas, clay between timbers, and wood
// that nobody painted. A town's program does without (`looks` in ruin.rs).

// Canvas over a stall, undyed or with stripes that the sun bleached, and the coarse
// cloth of a sack. Rain left dirt where it stood, and the sun shines through.
fn canvas(c:Cut)->Finish{
    let q=c.own;
    let sack=c.paint==24;
    let slow=grains(q,.34);
    let blot=grains(q+.05*slow,.085);
    let near=fine(c,.0030);
    let thread=select(.0011,.0026,sack);
    let weft=detail(c,q*vec3(.10,1.,1.),thread);
    let warp=detail(c,q*vec3(1.,.10,1.),thread);
    var color=mix(vec3(.560,.505,.400),vec3(.700,.650,.540),slow.x);
    if sack {color=mix(vec3(.270,.195,.110),vec3(.380,.290,.175),slow.x);}
    // Stripes run up the slope. The middle of a width is dyed, so a tongue at the hem
    // is of one colour.
    let aside=select(q.x,q.y,abs(ascent.x)>abs(ascent.y));
    let across=abs(fract(aside/.30+.5)-.5)*.30-.075+.0012*(weft.x-.5);
    let dyed=(1.-smoothstep(-.0004-.5*c.pixel,.0004+.5*c.pixel,across))*step(21.,f32(c.paint))*step(f32(c.paint),23.);
    var dye=vec3(.430,.090,.062);
    if c.paint==22 {dye=vec3(.500,.300,.075);}
    if c.paint==23 {dye=vec3(.085,.150,.210);}
    dye=mix(dye,color,.16+.26*smoothstep(.35,.75,slow.y));
    color=mix(color,dye,dyed);
    color*=1.-near*(.30*weft.x+.26*warp.y-.10);
    // Seams between two widths, and folds that never came out.
    let hem=1.-smoothstep(.006,.0085+c.pixel,abs(c.edge-.014));
    color*=1.-.16*hem*fine(c,.012);
    let crease=grains(vec3(q.x*.25,q.y,q.z)+.06*slow,.050);
    let dirt=smoothstep(.50,.82,.6*blot.x+.4*slow.z);
    color=mix(color,color*vec3(.52,.47,.38),.55*dirt);
    color=mix(color,vec3(.120,.115,.060),.35*smoothstep(.62,.85,.5*blot.y+.5*slow.y));
    if c.up<-.15 {color*=1.9;}
    let relief=(.0003*weft.y+.0003*warp.x)*near+.004*crease.x+select(.006,.014,sack)*slow.y;
    return Finish(min(color,vec3(.86)),relief,vec3(0.),.95,0.);
}
// Clay with straw in it between the timbers of a wall, brushed with lime every other
// spring. Rain wore that thin here and there.
fn daub(c:Cut)->Finish{
    let q=c.own+vec3(c.tone*31.,0.,c.tone*17.);
    let slow=grains(q,.42);
    let lump=grains(q,.13);
    let dent=detail(c,q.yzx,.020);
    let sand=detail(c,q.zxy,.0038);
    let old=1.-c.fresh;
    var color=vec3(.715,.690,.620)*(.86+.14*slow.x+.10*(lump.x-.5)+.05*(sand.x-.5));
    let thin=smoothstep(.58,.78,.50*slow.y+.32*lump.y+.18*dent.y);
    color=mix(color,vec3(.470,.375,.255)*(.85+.3*dent.x),.62*thin);
    // Dirt gathers along the timbers, and algae where it stays wet.
    let rim=1.-smoothstep(.0,.13,c.edge+.09*(lump.z-.5));
    color*=1.-.34*rim*(.5+.5*slow.z);
    color=mix(color,vec3(.310,.330,.210),.30*rim*smoothstep(.55,.8,slow.z));
    color*=1.-.35*soot(c);
    // It split from top to bottom as it dried, for a hand's breadth here and there.
    let run=grains(vec3(q.xy,.08*q.z)+.006*dent,.15);
    let split=(1.-smoothstep(0.,.009,abs(run.x-.5)))*smoothstep(.50,.64,lump.z)*smoothstep(.42,.60,slow.z)*fine(c,.012);
    color*=1.-.42*split;
    // Within it is brown, with the straw that keeps it together.
    let straw=smoothstep(.62,.80,detail(c,vec3(q.x*.14,q.y,q.z)+.05*lump,.0050).x);
    var clay=vec3(.330,.225,.130)*(.70+.50*lump.x+.25*dent.x);
    clay=mix(clay,vec3(.560,.440,.230),.55*straw);
    color=mix(color,clay,smoothstep(.10,.35,c.fresh));
    let relief=.0075*lump.x+.0009*dent.x+.0006*sand.x-.0012*thin-.0014*split+.010*c.fresh*dent.y;
    return Finish(color*mix(1.,.9,1.-old),relief,vec3(0.),.95,0.);
}
// How wide a log split where it dried: thin lines along it that end in points, and
// on its ends one gap down to the heart and shorter ones around it.
fn checks(c:Cut,heart:vec2<f32>)->f32{
    if c.face==0 {
        let p=c.q.yz-heart;
        let far=length(p);
        let part=atan2(p.y,p.x)*1.75+c.tone*50.;
        let r=roll(vec3(floor(part),c.tone*997.,11.));
        let aside=abs(fract(part)-.3-.4*r.x)/1.75*far;
        let deep=smoothstep(0.,.05,far-select(.022+.085*r.y,.004,r.z>.86));
        let wide=deep*select(.0011,.0030,r.z>.86);
        return 1.-smoothstep(wide,wide+.0008+c.pixel,aside+step(deep,.01));
    }
    // Around a log, or across a board.
    let v=select(c.on.y,atan2(c.q.z-heart.y,c.q.y-heart.x)*.12,c.half.y>40.);
    let x=c.own.x;
    let row=floor(v/.038+c.tone*31.);
    let r=roll(vec3(row,c.tone*997.,13.));
    let at=x/(.45+.7*r.x)+r.y*9.;
    let k=roll(vec3(row,floor(at),c.tone*997.));
    let sway=.0035*sin(x*7.+k.y*40.)+.0012*sin(x*23.+k.z*40.);
    let aside=abs((fract(v/.038+c.tone*31.)-.3-.4*k.y)*.038+sway);
    let wide=(.0006+.0034*k.z*k.z*k.z)*sin(3.1416*fract(at))*step(k.x,.62);
    return covers(c,aside,wide);
}
// Pine that nobody painted. Sun and rain turn it grey, it stays brown where little
// of them gets to, and it splits along the grain as it dries.
fn greyed(c:Cut,wood:vec4<f32>,g:Grain,heart:vec2<f32>)->Finish{
    let out=1.-c.inside;
    let blot=grains(vec3(c.own.x*.30,c.own.yz),.16);
    let streak=detail(c,vec3(c.own.x*.035,c.own.yz),.011);
    let kind=fract(c.tone*7.9);
    let grey=mix(vec3(.330,.305,.270),vec3(.455,.435,.400),fract(c.tone*3.7));
    let brown=mix(vec3(.265,.175,.105),vec3(.335,.235,.150),kind);
    let end=select(0.,1.,c.face==0);
    let sun=clamp(.62+.30*c.up+.80*(blot.x-.5)+.45*(streak.x-.5)+.3*(kind-.5)-.25*end,0.,1.)*out;
    var color=mix(mix(wood.rgb*vec3(.72,.62,.52),brown,.35+.45*out),grey,sun);
    // Soft wood wears off between the hard rings.
    color*=1.-.34*g.late*fine(c,.006);
    color*=.76+.26*g.fibre.x+.22*streak.y;
    color=mix(color,color*vec3(.50,.40,.32),.8*g.knot);
    let split=checks(c,heart)*(1.-c.fresh);
    color*=1.-.80*split;
    // Rain runs down it and leaves dirt below.
    color=mix(color,color*vec3(.55,.52,.47),out*.50*smoothstep(.55,.85,blot.y));
    color=mix(color,vec3(.095,.082,.058),out*.6*exp(-c.high/.22)*(.5+.7*blot.z));
    let relief=.6*wood.a+(.0010*g.late+.0008*g.fibre.y)*fine(c,.005)-.005*split*fine(c,.006);
    return Finish(color,relief,vec3(0.),.86,0.);
}
// Oak that stood in the weather for a hundred years: the fibres on its face are
// silver, it opened along them, and green grows on it where it stays wet.
fn silvered(c:Cut,wood:vec4<f32>)->vec4<f32>{
    let out=(1.-c.inside)*(1.-c.fresh);
    let blot=grains(vec3(c.own.x*.30,c.own.yz),.16);
    let streak=detail(c,vec3(c.own.x*.035,c.own.yz),.009);
    let fibre=detail(c,vec3(c.own.x*.030,c.own.yz),.0016);
    var silver=mix(vec3(.400,.375,.325),vec3(.545,.525,.475),fract(c.tone*9.1));
    silver*=.62+.30*fibre.x+.46*streak.y;
    let damp=smoothstep(.50,.80,blot.y+.35*exp(-c.high/.30));
    silver=mix(silver,vec3(.255,.285,.130)*(.6+.8*streak.x),.62*damp);
    var color=mix(wood.rgb,silver,out*clamp(.84+.7*(blot.x-.5),0.,1.));
    let split=checks(c,heartwood(c.tone,.20))*out;
    color*=1.-.82*split;
    return vec4(color,mix(wood.a,.0010*fibre.y*fine(c,.005)-.006*split*fine(c,.006),out));
}

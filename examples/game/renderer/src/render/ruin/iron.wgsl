// Iron from the forge: the hammer left flats all over it, and scale as dark as
// slate. Rust begins where rain stands.
fn iron(c:Cut)->Finish{
    let q=c.own;
    if c.paint==64 {return railing(c);}
    if c.paint==65 {return bronze(c);}
    if c.paint==66 {return gilt(c);}
    if c.face==4 {return coals(c);}
    let old=c.paint==72;
    if c.paint>0 && !old {return tin(c);}
    let blow=strewn(q,.017);
    let slow=grains(q,.060);
    let pit=mix(vec3(.5),grains(q,.0030),fine(c,.004));
    let out=1.-c.inside;
    let rust=smoothstep(.42,.80,.62*slow.x+.24*pit.x+.10*slow.y+.10*out-.12*c.inside+select(0.,.16,old));
    var color=mix(vec3(.034,.034,.037),vec3(.066,.065,.068),blow.y)*(.8+.4*pit.y);
    let bloom=mix(vec3(.070,.032,.017),vec3(.200,.085,.034),pit.x*.5+slow.z*.5);
    // Soot and heat keep that of a fire bowl dark.
    color=mix(color,bloom*select(vec3(1.),vec3(.42,.50,.62),old),rust);
    // Edges are rubbed bright.
    let rub=(1.-smoothstep(.0005,.0030,c.edge+.002*(slow.y-.5)))*(1.-rust)*fine(c,.004);
    color=mix(color,vec3(.200,.200,.205),.6*rub);
    color=mix(color,vec3(.330,.330,.335),.8*c.fresh);
    let relief=(.0009*blow.x/.017)*fine(c,.012)+.0004*rust*pit.z*fine(c,.004)+eased(c,.0022);
    return Finish(color,relief,vec3(0.),mix(.44+.12*pit.y,.93,rust),.35*(1.-rust));
}
// What a fire left in its bowl: lumps of charcoal, some of them grey with ash, over
// others that still glow.
fn coals(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.21);
    let mid=grains(q,.024);
    let grit=detail(c,q,.0036);
    let lump=cracked(ASLANT*(q+.026*(mid-.5))/.046);
    let gap=max(.046*lump.x+.0040*(grit.x-.5),0.);
    let heat=smoothstep(.34,.66,.8*slow.x+.2*mid.y);
    let deep=1.-smoothstep(.0010,.0080,gap);
    let ash=smoothstep(.42,.72,.30*slow.y+.35*lump.y+.35*grit.y)*(1.-deep)*(1.-.6*heat);
    let color=mix(vec3(.013,.011,.010)*(.5+grit.z),vec3(.270,.258,.245)*(.55+.7*grit.z),.8*ash);
    let own=smoothstep(.55,.95,lump.w)*(.45+.6*grit.y);
    let warm=exp(-gap/mix(.0160,.0055,fine(c,.010)))*(.65+.6*mid.z)+.62*own+.12;
    shines=smoulders(heat*min(warm,1.05))*(1.-.6*ash);
    return Finish(color*(1.-.7*deep),.013*smoothstep(0.,.016,gap)*fine(c,.016)+.0010*grit.z,vec3(0.),.96,0.);
}
// Bronze that is green with age, and brown where it is not.
fn bronze(c:Cut)->Finish{
    let slow=grains(c.own,.048);
    let pit=detail(c,c.own,.0019);
    let green=.45+.55*smoothstep(.30,.62,.62*slow.x+.38*pit.x);
    var color=mix(vec3(.052,.036,.022),vec3(.125,.083,.042),slow.y);
    color=mix(color,mix(vec3(.165,.215,.165),vec3(.400,.445,.360),.55*pit.y+.45*slow.z),.92*green);
    let rub=(1.-smoothstep(.0004,.0026,c.edge+.0018*(slow.y-.5)))*fine(c,.004);
    color=mix(color,vec3(.330,.225,.105),.55*rub);
    color=mix(color,vec3(.700,.480,.250),.8*c.fresh);
    let relief=.0005*pit.z*green+eased(c,.0024);
    let far=length(c.on);
    // Only what is round has no edge: this is a bowl full of ashes.
    if c.face==2 && c.rise.z>.5 && c.half.x>9. && far<.27 {
        let crumb=strewn(c.own,.012);
        let burnt=step(.72,crumb.w)*fine(c,.010);
        let ash=mix(vec3(.330,.315,.295)*(.70+.6*slow.x),vec3(.030,.027,.025),burnt);
        return Finish(ash*smoothstep(.30,.24,far),.004*crumb.y*fine(c,.010)-.010*smoothstep(.27,.24,far),vec3(0.),.96,0.);
    }
    return Finish(color,relief,vec3(0.),mix(.36+.12*pit.y,.88,green)-.3*rub,.6*max(1.-green,c.fresh));
}
// Leaf of gold on a letter. It lies in squares over red clay, which shows where rain
// has worn it, and a dark line runs around it.
fn gilt(c:Cut)->Finish{
    let slow=grains(c.own,.043);
    let grit=detail(c,c.own,.0016);
    let worn=smoothstep(.62,.74,.6*slow.x+.3*grit.x+.16*(1.-smoothstep(0.,.006,c.edge)));
    var color=vec3(.860,.590,.190)*(.80+.30*slow.y);
    color=mix(color,vec3(.300,.085,.040),.8*worn);
    color=mix(color,vec3(.045,.030,.022),.85*(1.-smoothstep(.0014,.0024,c.edge))*fine(c,.003));
    return Finish(color,.0001*slow.z+.00008*grit.y,vec3(0.),mix(.36,.7,worn),.35*(1.-worn));
}
// Iron that is painted black every ten years. It rusts first where two pieces
// meet and rain stands, in pinholes that run out below.
fn railing(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.31);
    let brush=detail(c,q*vec3(.15,1.,1.),.0028);
    let hole=strewn(q,.021);
    let rim=exp(-max(c.edge,0.)/.0030);
    let weak=.5*slow.x+.3*slow.y+.10*rim+.10*(1.-c.inside);
    let near=fine(c,.006);
    let pin=(1.-smoothstep(.3,1.,hole.x/(.0045*hole.y+.0004)))*smoothstep(.46,.62,weak)*near;
    let run=detail(c,vec3(q.x*.10,q.yz),.0032).x;
    let rust=clamp(pin+.55*smoothstep(.62,.78,weak+.16*(run-.5)),0.,1.);
    var color=vec3(.020,.021,.023)*(.85+.30*brush.x)+vec3(.012)*smoothstep(.4,.8,slow.z);
    color=mix(color,mix(vec3(.060,.029,.017),vec3(.150,.066,.030),run),.75*rust);
    color=mix(color,vec3(.330,.330,.335),.8*c.fresh);
    let relief=.00014*brush.y*near-.0005*pin+.0004*slow.y*near+eased(c,.0016);
    return Finish(color,relief,vec3(0.),mix(.36+.14*slow.x,.9,rust),0.);
}
// Enamel on the steel of a stove (black) or a fridge (white), with the wipes of
// a cloth on it.
fn enamel(c:Cut)->Finish{
    let wipe=grains(vec3(c.own.x*.25,c.own.yz),.045);
    let rub=(1.-smoothstep(.0,.0016,c.edge))*fine(c,.002);
    var color=select(vec3(.058,.059,.063)*(.85+.30*wipe.x),vec3(.740,.745,.735)*(.97+.05*wipe.x),c.paint==2);
    color=mix(color,vec3(.060,.060,.062),.6*rub*wipe.y);
    color=mix(color,vec3(.330,.330,.335),.8*c.fresh);
    return Finish(color,eased(c,.0024),vec3(0.),.14+.14*wipe.x+.4*c.fresh,.2*c.fresh);
}

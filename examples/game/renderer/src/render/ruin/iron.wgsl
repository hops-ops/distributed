// Iron from the forge: the hammer left flats all over it, and scale as dark as
// slate. Rust begins where rain stands.
fn iron(c:Cut)->Finish{
    let q=c.own;
    if c.paint==64 {return railing(c);}
    if c.paint>0 {return tin(c);}
    let blow=strewn(q,.017);
    let slow=grains(q,.060);
    let pit=mix(vec3(.5),grains(q,.0030),fine(c,.004));
    let out=1.-c.inside;
    let rust=smoothstep(.42,.80,.62*slow.x+.24*pit.x+.10*slow.y+.10*out-.12*c.inside);
    var color=mix(vec3(.034,.034,.037),vec3(.066,.065,.068),blow.y)*(.8+.4*pit.y);
    color=mix(color,mix(vec3(.070,.032,.017),vec3(.200,.085,.034),pit.x*.5+slow.z*.5),rust);
    // Edges are rubbed bright.
    let rub=(1.-smoothstep(.0005,.0030,c.edge+.002*(slow.y-.5)))*(1.-rust)*fine(c,.004);
    color=mix(color,vec3(.200,.200,.205),.6*rub);
    color=mix(color,vec3(.330,.330,.335),.8*c.fresh);
    let relief=(.0009*blow.x/.017)*fine(c,.012)+.0004*rust*pit.z*fine(c,.004)+eased(c,.0022);
    return Finish(color,relief,vec3(0.),mix(.44+.12*pit.y,.93,rust),.35*(1.-rust));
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
    var color=select(vec3(.016,.017,.019)*(.85+.30*wipe.x),vec3(.740,.745,.735)*(.97+.05*wipe.x),c.paint==2);
    color=mix(color,vec3(.060,.060,.062),.6*rub*wipe.y);
    color=mix(color,vec3(.330,.330,.335),.8*c.fresh);
    return Finish(color,eased(c,.0024),vec3(0.),.14+.14*wipe.x+.4*c.fresh,.2*c.fresh);
}

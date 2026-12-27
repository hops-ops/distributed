// Iron from the forge: the hammer left flats all over it, and scale as dark as
// slate. Rust begins where rain stands.
fn iron(cut:Cut)->Finish{
    var c=cut;
    if c.paint==1 || c.paint==2 {return enamel(c);}
    var mouth=vec4(0.,0.,0.,1.);
    if c.paint==3 {mouth=look_into(&c);}
    let q=c.own;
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
    return Finish(color*mouth.w,relief,mouth.xyz,mix(.44+.12*pit.y,.93,rust),.35*(1.-rust));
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

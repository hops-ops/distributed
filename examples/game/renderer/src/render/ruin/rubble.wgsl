// What was laid by eye: rough stones, the mortar between them, and old timber.
fn rubble(c:Cut,kind:i32)->Finish{
    let old=1.-c.fresh;
    if kind==3 {
        let wood=oak(c.own,c.tone,c.fresh,c.away);
        return Finish(wood.rgb*(1.-.22*smoothstep(.049,.018,c.edge)*old),wood.a,vec3(0.),.84,0.);
    }
    if kind==2 {return pointing(c);}
    // Every stone came from another part of the quarry.
    let r=fract(c.tone*vec4(5.1,9.7,13.3,3.7));
    let q=c.own+vec3(c.tone*17.,r.y*9.,r.w*23.);
    let lump=grains(q,.075);
    let dent=detail(c,q.yzx,.021);
    let grit=detail(c,q.zxy,.0065);
    let sand=detail(c,q.yxz,.0021);
    var color:vec3<f32>;
    var core:vec3<f32>;
    var relief=.018*lump.x+.0085*dent.x+.0018*grit.x+.0005*sand.x;
    if kind==1 {
        // From buff to a warm grey, and now and then a red one.
        color=mix(vec3(.420,.365,.285),vec3(.520,.485,.410),r.x);
        color=mix(color,vec3(.390,.385,.360),step(.62,r.y));
        color=mix(color,vec3(.370,.305,.270),step(.90,r.z));
        core=mix(vec3(.590,.480,.340),vec3(.640,.560,.440),r.x);
        // A mason lays a stone the way it lay in the quarry, so its layers run
        // level, and the soft ones wash out.
        let bed=detail(c,vec3(q.x*.30,q.y+.022*lump.y,q.z*.30),.015);
        let soft=smoothstep(.35,.75,bed.x)*mix(.2,1.,r.w)*smoothstep(.30,.60,lump.z);
        color*=.92+.22*bed.y-.16*soft;
        relief-=.0075*soft*old;
        let hole=pocks(c,q,.030,.7*smoothstep(.45,.75,lump.z))*old;
        color*=1.-min(.45,110.*hole);
        relief-=hole;
    } else {
        // Grey, some of it blue or brown, with the grains of granite.
        color=mix(vec3(.290,.300,.305),vec3(.490,.490,.475),r.x);
        color=mix(color,vec3(.310,.285,.285),step(.78,r.y));
        color=mix(color,vec3(.420,.375,.305),step(.88,r.z));
        core=mix(vec3(.420,.415,.405),vec3(.540,.525,.495),r.x);
        let mixed=granite(c,q);
        color*=mixed;
        core*=mixed;
    }
    // The hammer took off one flake after the other.
    let flake=strewn(q+.024*(dent-.5),.050);
    let tilt=(flake.yzw-.5)*mix(.35,1.05,r.w);
    color*=(.78+.44*lump.y)*(.90+.20*flake.y);
    color*=1.+.34*(dent.y-.5)+.46*(grit.y-.5)+.40*(sand.y-.5);
    // Rain left a pale crust on some.
    let crust=smoothstep(.52,.74,.5*lump.x+.3*dent.z+.2*grit.z+.10*(r.z-.5));
    color=mix(color,vec3(.500,.490,.450)*(.80+.40*sand.z),.50*crust*old);
    // Mortar stuck to its rim, and dirt where that fell off.
    let rim=smoothstep(.026,.002,c.edge+.026*(dent.x-.5));
    color=mix(color,color*vec3(.50,.46,.41),rim*old);
    color*=1.-.45*soot(c)*(.6+.4*dent.y)*old;
    let grown=lichen(c,q,.15+.55*r.z+.25*c.up);
    color=mix(color,grown.rgb,grown.a);
    // The inside of a stone is clean.
    color=mix(color,core*(.80+.25*grit.x+.25*sand.x),.90*c.fresh);
    relief+=c.fresh*(.010*dent.y+.004*grit.y);
    return Finish(color,relief,tilt,.92,0.);
}
// Lime with coarse sand and small pebbles in it, washed out here and there.
fn pointing(c:Cut)->Finish{
    let q=c.own;
    let lump=grains(q,.060);
    let dent=detail(c,q.yzx,.014);
    let grit=detail(c,q.zxy,.0045);
    let sand=detail(c,q.yxz,.0017);
    let stone=strewn(q,.017);
    let pebble=(1.-smoothstep(.0028,.0040,stone.x-.0016*stone.y))*step(.45,stone.w)*fine(c,.007);
    var color=mix(vec3(.470,.435,.375),vec3(.640,.605,.535),.6*lump.x+.4*dent.x);
    color*=1.+.50*(grit.x-.5)+.60*(sand.x-.5);
    color=mix(color,mix(vec3(.230,.215,.200),vec3(.520,.470,.400),stone.z),.8*pebble);
    let hollow=smoothstep(.55,.80,.6*lump.y+.4*dent.y);
    color*=1.-.40*hollow;
    color*=1.-.45*soot(c)*(1.-c.fresh);
    let relief=.006*lump.x+.0035*dent.x+.0012*grit.x+.0006*sand.x+.0018*pebble-.006*hollow;
    return Finish(color,relief,vec3(0.),.96,0.);
}

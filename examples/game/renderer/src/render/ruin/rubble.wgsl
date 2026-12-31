// What was laid by eye: rough stones, the mortar between them, and old timber.
fn rubble(c:Cut,kind:i32)->Finish{
    let old=1.-c.fresh;
    if kind==3 {
        let wood=oak(c);
        return Finish(wood.rgb*(1.-.22*smoothstep(.049,.018,c.edge)*old),wood.a,vec3(0.),.84,0.);
    }
    if kind==2 {return pointing(c);}
    // Every stone came from another part of the quarry, unless all are from one bed.
    var r=fract(c.tone*vec4(5.1,9.7,13.3,3.7));
    if c.paint%8==1 {r=vec4(.40+.25*r.x,.5*r.yz,r.w);}
    let q=c.own+vec3(c.tone*17.,r.y*9.,r.w*23.);
    let lump=grains(q,.075);
    let dent=detail(c,q.yzx,.021);
    let grit=detail(c,q.zxy,.0065);
    let sand=detail(c,q.yxz,.0021);
    var color:vec3<f32>;
    var core:vec3<f32>;
    var relief=.0110*lump.x+.0060*dent.x+.0030*grit.x+.0008*sand.x;
    let below=1.-smoothstep(.25,.62,.30*lump.x+.40*dent.x+.30*grit.x);
    let side=1.-smoothstep(-.004,.034,c.edge+.030*(dent.x-.5)+.012*(grit.x-.5));
    hollow=max(.50*below,.90*side*side)*old;
    if kind==1 {
        // From buff to a warm grey, and now and then a red one.
        color=mix(vec3(.300,.270,.220),vec3(.640,.605,.535),r.x);
        color=mix(color,vec3(.340,.350,.352)*(.8+.5*r.x),step(.70,r.y));
        color=mix(color,vec3(.360,.300,.268),step(.92,r.z));
        core=mix(vec3(.560,.480,.365),vec3(.620,.560,.460),r.x);
        if c.paint>=8 {
            // That of the steppe has more iron in it.
            color=mix(vec3(.430,.300,.180),vec3(.690,.545,.360),r.x);
            color=mix(color,vec3(.480,.265,.165),step(.80,r.z));
            core=mix(vec3(.560,.450,.315),vec3(.620,.530,.395),r.x);
        }
        // Few still show the layers that they were laid down in.
        let bed=detail(c,vec3(q.x*.20,q.y+.030*lump.y,q.z*.20),.024);
        color*=1.+.22*(bed.x-.5)*step(.90,r.w)+.10*(bed.y-.5);
        let hole=pocks(c,q,.030,.7*smoothstep(.45,.75,lump.z))*old;
        color*=1.-min(.45,110.*hole);
        relief-=hole;
    } else {
        // Grey, some of it blue or brown.
        color=mix(vec3(.210,.210,.205),vec3(.660,.645,.605),r.x);
        color=mix(color,vec3(.315,.292,.290),step(.80,r.y));
        color=mix(color,vec3(.420,.370,.290)*(.6+.7*r.x),step(.70,r.z));
        core=mix(vec3(.420,.415,.405),vec3(.540,.525,.495),r.x);
        let mixed=granite(c,q);
        color*=mixed;
        core*=mixed;
    }
    // The hammer took off one flake after the other, and each left a flat scar.
    let flake=strewn((q+.030*(dent-.5))*vec3(.7,1.,.7),.055);
    var tilt=(flake.yzw-.5)*mix(.12,.45,r.w);
    color*=(.84+.32*lump.y)*(.95+.10*flake.y);
    color*=1.+.30*(dent.y-.5)+.44*(grit.y-.5)+.40*(sand.y-.5);
    // Rain left a pale crust on some.
    let crust=smoothstep(.52,.74,.5*lump.x+.3*dent.z+.2*grit.z+.10*(r.z-.5));
    color=mix(color,vec3(.500,.490,.450)*(.80+.40*sand.z),.60*crust*smoothstep(.45,.9,r.y)*old);
    color*=1.-.45*soot(c)*(.6+.4*dent.y)*old;
    let grown=lichen(c,q,.70*smoothstep(.55,1.,r.z)+.25*c.up);
    color=mix(color,grown.rgb,grown.a);
    // The inside of a stone is clean.
    if c.fresh>0. {
        let scar=scars(c,q+.020*(lump-.5),.075);
        color=mix(color,core*(.46+.60*grit.x+.45*sand.x)*(.80+.18*scar.ridge+.24*scar.tone),.90*c.fresh);
        relief=mix(relief,scar.relief+.0016*dent.y+.0009*grit.y+.0005*sand.x,c.fresh);
        tilt=mix(tilt,.65*scar.tilt,c.fresh);
    }
    return Finish(color,relief,tilt,.92,0.);
}
// Lime with coarse sand, washed out here and there. The mason pushed splinters
// of stone into it where the gap was wide.
fn pointing(c:Cut)->Finish{
    let q=c.own;
    let lump=grains(q,.060);
    let dent=detail(c,q.yzx,.014);
    let grit=detail(c,q.zxy,.0045);
    let sand=detail(c,q.yxz,.0017);
    var color=mix(vec3(.330,.322,.300),vec3(.480,.468,.435),.6*lump.x+.4*dent.x);
    color*=1.+.50*(grit.x-.5)+.60*(sand.x-.5);
    let washed=smoothstep(.55,.80,.6*lump.y+.4*dent.y);
    color*=1.-.45*washed;
    hollow=(.30+.50*washed)*(1.-c.fresh);
    let chip=strewn((q+.010*(dent-.5))*vec3(.26,1.,.26),.030);
    let there=step(.66,chip.w)*(1.-smoothstep(.0085,.0105,chip.x+.004*(grit.y-.5)));
    color=mix(color,mix(vec3(.300,.300,.295),vec3(.500,.480,.430),chip.y)*(.8+.4*grit.z),there);
    color*=1.-.45*soot(c)*(1.-c.fresh);
    let relief=.006*lump.x+.0035*dent.x+.0012*grit.x+.0006*sand.x+.0030*there-.006*washed;
    return Finish(color,relief,(chip.yzw-.5)*.35*there,.96,0.);
}

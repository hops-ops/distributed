// How feldspar, quartz and black mica change its colour, a few millimetres each.
fn granite(c:Cut,q:vec3<f32>)->f32{
    let large=detail(c,q.yzx,.0115);
    let middle=detail(c,q.zxy,.0050);
    let small=detail(c,q,.0023);
    let crowd=grains(q,.048).x;
    let mica=smoothstep(.60,.78,.7*small.x+.3*middle.x+.35*(crowd-.5));
    return (.86+.22*smoothstep(.42,.70,large.x)+.16*(middle.y-.5)+.14*(small.y-.5))*(1.-.36*mica);
}
// Big stones that masons squared: sandstone, granite and limestone. Each came
// from another bed, was dressed by another hand, and has weathered since. Paint 1
// is a finer limestone, for what is carved: jambs, arches and copings. Paint 3 was
// sawn for a house in a town, with sharp edges and thin joints.
fn ashlar(c:Cut,kind:i32)->Finish{
    let q=c.own;
    let old=1.-c.fresh;
    let r=fract(c.tone*vec4(5.1,9.7,13.3,31.7));
    let broad=grains(q,.23);
    let lump=grains(q.yzx,.055);
    let dent=detail(c,q.zxy,.013);
    let sand=detail(c,q,.0026);
    let grit=detail(c,q.yxz,.0062);
    let sharp=fine(c,.0032);
    let sawn=kind==3 && c.paint==3;
    let ochre=kind==0 && c.paint==9;
    let carved=sawn||ochre||(kind==3 && c.paint==1);
    // Feet wear a floor smooth where people walk. Elsewhere it keeps its dirt.
    let floor_=c.inside*smoothstep(.7,.9,c.up);
    let path=grains(c.place,1.1);
    let trodden=floor_*smoothstep(.40,.62,path.x);
    let coarse=select(1.,.35,carved)*(1.-.55*trodden);

    // Corners and edges have flaked off, on some much more than on others.
    let sharper=select(1.,.22,sawn);
    let flake=smoothstep(.58,.80,lump.x)*.020*r.z*sharper;
    let worn=mix(.008,.042,r.x*r.x)*sharper*mix(1.,.25+.9*lump.y,floor_);
    let joint=mortar(c,.0028+.0060*r.y*lump.z*sharper+.0040*(dent.x-.5)*fine(c,.012)+flake,.020,worn);

    var color=mix(vec3(.420,.345,.245),vec3(.440,.385,.300),r.x);
    if kind==0 {color=mix(color,vec3(.380,.270,.200),.7*step(.88,r.y));}
    if kind==1 {color=mix(vec3(.300,.265,.225),vec3(.330,.325,.315),r.x);}
    if kind==3 {color=mix(vec3(.440,.405,.330),vec3(.520,.505,.455),r.x);}
    if carved {color=mix(vec3(.510,.485,.415),vec3(.570,.555,.500),r.x);}
    if ochre {color=mix(vec3(.530,.430,.300),vec3(.600,.510,.385),r.x);}
    var core=color*1.15;
    // One bed is paler than the next, and whole stretches of a wall weathered
    // alike.
    let zone=grains(c.place,2.9);
    let differ=select(vec2(.74,1.20),vec2(.88,1.10),kind==3||ochre);
    color*=mix(differ.x,differ.y,r.w)*(.80+.40*smoothstep(.25,.75,zone.x));
    // Iron rusted in some stretches, and others went grey.
    color=mix(color,vec3(dot(color,vec3(.3,.6,.1)))*vec3(1.05,1.,.92),.70*smoothstep(.50,.72,.75*zone.y+.25*fract(c.tone*71.3)));
    color*=mix(vec3(1.),vec3(1.06,1.,.85),smoothstep(.42,.72,zone.z)*f32(kind!=1));
    var relief=0.;
    if kind==1 {
        let mixed=granite(c,q);
        color*=mixed;
        core*=mixed;
        relief+=.0012*mixed;
        // Iron out of the mica stained it along the edges.
        color=mix(color,color*vec3(1.10,.98,.84),smoothstep(.40,.85,broad.y+.35*(1.-smoothstep(0.,.07,joint.edge))));
    } else {
        // The beds in which it was laid down.
        let bed=grains(vec3(q.x*.09,c.level+.05*broad.x+.3*c.tone,q.z*.09)+.004*lump,mix(.012,.030,r.z));
        color*=1.+(.24*(bed.x-.5)+.10*(bed.y-.5))*mix(1.,.40,f32(kind==3))*(.4+1.2*r.y);
        relief+=.0026*(bed.x-.5)*r.w;
        color*=1.+.42*(sand.x-.5)*sharp;
        color=mix(color,color*vec3(1.06,.95,.80),smoothstep(.45,.85,broad.y+.25*(bed.x-.5))*f32(kind!=3));
    }
    color*=mix(1.,(.80+.40*broad.x)*(.86+.28*lump.y)*(.88+.24*dent.y)*(.84+.32*grit.y),coarse);
    relief+=coarse*(.0075*broad.z+.0050*lump.y+.0022*dent.z*fine(c,.015)+.0020*grit.x+.0006*sand.x*sharp);

    // What tool the mason had, and how much of that the weather left.
    // Least of it on what looks up: rain stands there, and feet wear it off.
    let left=smoothstep(.36,.66,broad.x*.6+lump.z*.4)*old*coarse*(1.-.6*trodden)*(1.-.85*smoothstep(.6,.9,c.up));
    if r.z<.40 {
        // The point: a pit for each blow.
        let blow=strewn(q,.017);
        let pit=1.-smoothstep(.10,.52,blow.x/.017);
        relief-=.0034*pit*left*fine(c,.014);
        color*=1.-.20*pit*left*fine(c,.014);
    } else if r.z<.60 {
        // The broad chisel: furrows, one row beside the other.
        let slant=select(-1.,1.,r.w>.5)*mix(.35,1.1,r.y);
        let row=floor((c.on.x+slant*c.on.y)/.11);
        let cut=(c.on.y-slant*c.on.x)/.0125+.8*lump.x+3.*fract(row*.37);
        let furrow=abs(fract(cut)-.5)*2.;
        relief-=.0019*furrow*left*fine(c,.011);
        color*=1.-.14*furrow*left*fine(c,.011);
    }
    // Some have a margin dressed smooth, to set the straightedge on.
    let margin=step(.70,r.y)*step(.13,min(c.half.x,c.half.y))*old;
    relief+=.0045*margin*smoothstep(.022,.040,joint.edge+.008*(dent.y-.5)+.008*(lump.y-.5));

    // Pits where softer grains fell out.
    let hole=pocks(c,q,.030,smoothstep(.35,.75,lump.z)*select(.9*coarse,.3,kind==1))*old;
    color*=1.-min(.45,110.*hole);
    relief-=hole;

    // Weather: soot in streaks, clean edges, lichen.
    let dirt=soot(c);
    let crust=mix(vec3(.105,.100,.088),vec3(.200,.195,.170),lump.y);
    color=mix(color,color*.35+.55*crust,.78*dirt*(.55+.45*dent.y)*old);
    // High up, algae hang down black where the rain does.
    let hangs=curtain(c)*old;
    color=mix(color,crust*(.42+.50*dent.y),.80*hangs*(.60+.40*lump.x));
    let much=.12+.70*smoothstep(.36,.72,.6*broad.y+.4*r.y+.30*c.up);
    // Nothing holds on for long where an edge is free: feet, frost and rain take
    // it, and some of the stone.
    let nose=old*select(1.,.3,sawn||ochre)*(1.-smoothstep(.2,1.,free(c)/(.012+.055*lump.y*(.5+r.z))));
    color=mix(color,core*(.72+.36*dent.x)*(.85+.30*grit.x),.65*nose);
    relief-=.004*nose*lump.x;
    let grown=lichen(c,q,much)*vec4(1.,1.,1.,1.-.8*nose);
    color=mix(color,grown.rgb,grown.a);
    // Old crusts of it are as large as a hand.
    let crusts=lichen(c,.45*q.zxy,.55*much+.22*hangs);
    color=mix(color,1.10*crusts.rgb,.75*crusts.a);
    relief+=.0009*max(grown.a,crusts.a);
    // It creeps in from some joints, a finger or a hand wide, and not from others.
    let creeps=.10*smoothstep(.42,.75,path.y+.35*(broad.y-.5));
    let grime=floor_*(1.-smoothstep(0.,max(creeps,1.e-4),joint.edge+.05*(lump.x-.4)));
    color*=1.-.40*grime*(.6+.6*dent.x);

    // Thin joints of lime, washed out here and there, or packed with dust.
    let lime=mix(vec3(.120,.110,.092),vec3(.440,.410,.345),smoothstep(.38,.70,broad.z+.3*(dent.x-.5)));
    color=mix(color,lime*(.75+.5*sand.y),joint.fill*old);
    relief=relief*(1.-joint.fill)+joint.relief*old*(1.-.75*floor_*smoothstep(.40,.65,path.z+.4*(broad.x-.5)));

    // None was set quite like the next, so each has a light of its own.
    var tilt=(r.xyz-.5)*mix(.16,.05,max(f32(carved),floor_));
    // A break is clean, and paler than what stood in the weather.
    if c.fresh>0. {
        let large=scars(c,q+.030*(lump-.5),.120);
        let small=scars(c,q.zxy+.010*(dent-.5),.034);
        // Where the blow fell it is crushed.
        let crushed=smoothstep(.40,.62,broad.y);
        core=1.1*mix(core,vec3(dot(core,vec3(.3,.6,.1))),.30)*(.72+.56*sand.x)*(.82+.36*grit.x);
        core*=(.80+.36*large.tone)*mix(1.,.84+.32*small.tone,crushed);
        color=mix(color,core,.95*c.fresh);
        relief=mix(relief,large.relief+.6*small.relief+.0012*grit.x+.0005*sand.y,c.fresh);
        tilt=mix(tilt,.95*large.tilt+mix(.20,.70,crushed)*small.tilt,c.fresh);
    }
    return Finish(color,relief,tilt,mix(.92,.88,f32(kind==1))-.46*trodden*(1.-joint.fill)*(1.-grime),0.);
}

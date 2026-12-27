// What is on and in the walls of a house, plasterboard and glass wool, and the
// sheep's wool on its floor.
fn lining(c:Cut,kind:i32)->Finish{
    if kind==11 && c.paint==4 {return straw(c);}
    if kind==11 && c.paint>0 {return woven(c);}
    if kind==11 {return wool(c);}
    let q=c.own;
    let slow=grains(q,.45);
    var fuzz=vec3(.5);
    var look:Finish;
    if c.paint>0 && c.inside>.5 {
        // Paint from a roller: it stands in small round lumps.
        let nap=detail(c,q,.0046);
        look.color=select(vec3(.375,.440,.325),vec3(.770,.735,.650),c.paint!=2);
        look.color*=.975+.05*slow.x+.035*(nap.x-.5);
        // Shoes, chairs and hands.
        if c.high<1.4 {
            let scuff=smoothstep(.66,.80,grains(q,.075).x)*(1.-smoothstep(.55,.95,c.high));
            look.color*=1.-.07*scuff;
        }
        look.relief=.00028*nap.x*nap.y*2.;
        look.rough=.66;
    } else {
        fuzz=detail(c,q,.0019);
        look=Finish(vec3(.770,.735,.650)*(.97+.05*slow.x+.03*(fuzz.x-.5)),.00005*fuzz.y,vec3(0.),.90,0.);
    }
    if c.paint==3 && c.inside<=.5 {
        look=laths(c);
    } else if c.paint>0 && c.inside<=.5 {
        // The paper on its back is made of old ones.
        look.color=vec3(.420,.360,.280)*(.94+.12*fuzz.x+.08*(slow.y-.5));
    } else if c.paint==0 && c.face==2 {
        // Filler over the tape on its joints and over the screws, drawn out
        // thin with a broad knife and sanded.
        let drawn=grains(vec3(q.x*.30,q.yz),.022);
        let tape=1.-smoothstep(.048,.080,c.edge+.020*(drawn.x-.5));
        let steps=max(round(2.*c.half/vec2(.300,.400)),vec2(1.));
        let gap=2.*c.half/steps;
        let at=c.on+c.half;
        let k=round(at/gap);
        let r=roll(vec3(k,c.tone*97.));
        let to=(at-k*gap+.014*(r.xy-.5))*mix(vec2(.80,1.1),vec2(1.1,.80),step(.5,r.z));
        let dab=1.-smoothstep(.016,.031,length(to)+.010*(drawn.y-.5));
        let inner=step(.5,min(k.x,steps.x-k.x))*step(.5,min(k.y,steps.y-k.y));
        let filler=max(tape*(.72+.28*drawn.z),dab*inner);
        look.color=mix(look.color,vec3(.815,.805,.780)*(.97+.05*drawn.y),.85*filler);
        look.relief+=(.0006*filler+.00012*filler*drawn.z)*fine(c,.012);
        look.rough=mix(.90,.82,filler);
    }
    if c.face<2 && c.paint!=3 {
        // The paper is folded over its long sides, and the short ones are cut.
        look.color=mix(look.color,vec3(.700,.695,.680)*(.86+.24*fuzz.x),select(.25,.95,c.face==0));
    }
    if c.fresh<=.01 {return look;}
    // Within it is gypsum. The paper tears farther than that breaks.
    let chalk=grains(q,.011);
    let torn=smoothstep(.10,.30,c.fresh+.18*(chalk.z-.5))*(1.-smoothstep(.45,.75,c.fresh));
    var gypsum=vec3(.690,.685,.670)*(.82+.30*chalk.x);
    gypsum*=1.-.35*smoothstep(.62,.80,chalk.y);
    look.color=mix(look.color,gypsum,smoothstep(.30,.62,c.fresh));
    look.color=mix(look.color,vec3(.470,.400,.310)*(.80+.40*fuzz.z),select(.75,0.,c.paint==3)*torn);
    look.relief+=c.fresh*(.0075*chalk.x+.0012*fuzz.x)*fine(c,.012);
    look.rough=mix(look.rough,.97,c.fresh);
    return look;
}
// Plaster in an old house was pressed between laths, thin strips of split wood
// that are nailed on level, and curls over them on their back.
fn laths(c:Cut)->Finish{
    const PITCH:f32=.046;
    let along=dot(c.own,1.-c.rise);
    let row=floor(c.level/PITCH);
    let r=roll(vec3(row,floor((along+.37*row)/1.2),floor(c.tone*97.)));
    let sway=grains(vec3(along,row,c.tone*7.),.21).x-.5;
    let up=(fract(c.level/PITCH)-.5)*PITCH+.004*sway;
    let grain=grains(vec3(along*.05,up,r.y),.0030);
    var wood=mix(vec3(.265,.180,.105),vec3(.430,.320,.200),.7*r.x+.3*sway)*(.66+.60*grain.x);
    wood*=1.-.45*smoothstep(.66,.80,grain.y);
    let lump=grains(vec3(along,c.level*1.4,c.tone*13.),.030);
    let crumb=detail(c,c.own,.0052);
    // How far it is from the rim of the plaster, which came through more here and
    // less there.
    let rim=.0190-abs(up)-.0150*smoothstep(.30,.78,lump.x)+.0030*(crumb.x-.5);
    let bare=smoothstep(-.0008,.0008,rim);
    var lime=vec3(.560,.525,.455)*(.62+.42*lump.x+.24*crumb.y);
    // Where little came through one looks into the gap.
    lime*=mix(.22,1.,smoothstep(.16,.42,lump.x));
    wood*=1.-.55*(1.-smoothstep(0.,.0055,rim));
    let bulge=.0080*sqrt(clamp(lump.x-.14,0.,1.))+.0009*crumb.x;
    return Finish(mix(lime,wood,bare),mix(bulge-.002,.0012*grain.x+.0010*r.z,bare)*fine(c,.02),vec3(0.),.95,0.);
}
// Threads of glass that were blown on a belt in layers, and hold air. They lie in
// long soft waves. Light goes far into it, so it has no hard shadows.
fn wool(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.11);
    let p=q+.040*(slow-.5);
    let wave=grains(p*vec3(.34,1.,1.),.030);
    let fold=grains(p*vec3(.40,1.,1.)+.016*(wave.yzx-.5),.0095);
    let fluff=detail(c,p*vec3(.60,1.,1.)+.006*(fold.zxy-.5),.0034);
    let hair=detail(c,p*vec3(.06,1.,1.)+.006*(fold-.5),.0014);
    let across=detail(c,p.yxz*vec3(.07,1.,1.)+.02*(wave-.5),.0015);
    let high=.36*wave.x+.26*fold.x+.20*fluff.x+.10*hair.x+.08*across.x;
    var color=mix(vec3(.720,.360,.365),vec3(.900,.600,.560),smoothstep(.24,.72,high));
    // Threads that came loose are nearly white, and the binder is brown.
    color=mix(color,vec3(.900,.740,.690),.45*smoothstep(.58,.80,.4*hair.y+.3*across.z+.3*fluff.y));
    color=mix(color,vec3(.680,.430,.300),.16*smoothstep(.60,.80,slow.y));
    // One sees its layers from the side.
    if c.face!=2 {
        let layer=grains(vec3(q.xy*.12,q.z+.010*slow.x),.0060);
        color*=.62+.66*layer.x;
    }
    // It has no edges, and light shines through the threads at its rim.
    let rim=1.-smoothstep(.0,.014,c.edge+.012*(fold.y-.5));
    color=mix(color,vec3(.900,.700,.660),.35*rim);
    let relief=.0046*wave.x+.0020*fold.x+.0007*fluff.x+.0004*(hair.x+across.x);
    return Finish(color,relief*mix(.4,1.,fine(c,.01))+eased(c,.014),vec3(0.),1.,0.);
}
// A sheaf: stalks that mostly run along it and cross each other a little, with a
// band of the same around its waist. Its ends are cut stalks, hollow and dark
// between.
fn straw(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.11);
    if c.face==0 {
        let stalk=strewn(vec3(q.x*.05,q.yz),.0085);
        let ring=smoothstep(.0012,.0022,stalk.x)*(1.-smoothstep(.0030,.0042,stalk.x));
        let seen=fine(c,.006);
        var end=mix(vec3(.430,.335,.175),vec3(.045,.030,.014)+vec3(.560,.420,.200)*ring*(.6+.6*stalk.y),seen);
        end*=.70+.55*slow.x;
        return Finish(end,.006*ring*seen,vec3(0.),.9,0.);
    }
    // Handfuls that lie over each other, then the stalks in them.
    let bent=.10*(slow.yz-.5);
    let lean=vec3(q.x,q.yz+bent*c.q.x);
    let hand=grains(lean*vec3(.045,1.,1.),.012);
    let gap=smoothstep(.40,.20,hand.x);
    let one=detail(c,lean*vec3(.028,1.,1.),.0042);
    let two=detail(c,vec3(q.x*.040,q.yz+(vec2(-.12,.10)-bent.yx)*c.q.x),.0060);
    let over=smoothstep(.58,.70,two.x);
    let high=mix(smoothstep(.30,.66,one.x),1.,over);
    var color=mix(vec3(.560,.430,.205),vec3(.800,.680,.420),clamp(.55*hand.y+.55*mix(one.y,two.y,over),0.,1.));
    color*=mix(1.,.38+.62*high,fine(c,.0042));
    // Some went grey, and it is dark deep between them.
    color=mix(color,color.ggg*vec3(1.02,1.,.88),.40*slow.y);
    color*=(.76+.40*slow.x)*(1.-.48*gap);
    let band=1.-smoothstep(.014,.020,abs(c.q.x));
    let twist=.5+.5*sin(420.*(atan2(c.q.z,c.q.y)*.14+1.4*c.q.x));
    color=mix(color,vec3(.440,.310,.130)*(.45+.65*twist),band);
    let relief=.009*smoothstep(.15,.75,hand.x)*fine(c,.012)+(.0045*high+.0030*over)*fine(c,.006);
    return Finish(color,mix(relief,.018+.004*twist*fine(c,.012),band),vec3(0.),.88,0.);
}
// A flat rug: each thread goes over one and under the next, and the rows are
// beaten close together. A curtain of the same hangs in round folds, no two alike,
// and over a cushion it is full in the middle and drawn in at its seams.
fn woven(c:Cut)->Finish{
    let q=c.own;
    let hangs=smoothstep(.7,.9,abs(c.rise.x));
    let sway=grains(vec3(q.x*.5,c.tone*31.,2.),.35)-.5;
    // A wide one hangs in several folds, which open towards its foot.
    let folds=max(round(c.half.y/.055),1.);
    let across=c.on.y/c.half.y+.7*sway.x/folds;
    let fold=clamp(2.*fract(.5*folds*(across+1.))-1.,-1.,1.);
    let swell=sqrt(max(1.-fold*fold,.03));
    let to=pow(min(abs(c.on)/c.half,vec2(1.)),vec2(4.));
    let full=(1.-to.x)*(1.-to.y);
    let stuffed=(1.-hangs)*(1.-smoothstep(.5,.9,c.up));
    let slow=grains(q*vec3(.35,1.,1.),.060);
    let bent=.0012*(grains(q,.022).xy-.5);
    let at=(q.xy+bent)/vec2(.0062,.0034);
    let row=floor(at.y);
    let over=sin(3.14159*(at.x+row));
    let round_=sqrt(max(1.-pow(2.*fract(at.y)-1.,2.),0.));
    let near=fine(c,.0034);
    let high=round_*(.55+.45*over*over);
    let hair=detail(c,q*vec3(.3,1.,1.),.0008);
    var color=select(select(vec3(.060,.088,.165),vec3(.640,.560,.425),c.paint==2),vec3(.335,.058,.044),c.paint==1);
    // No two hanks took the dye alike.
    color*=.86+.20*roll(vec3(row,c.tone*91.,1.)).x*near+.12*slow.x;
    color*=mix(.82,.50+.55*high,near)*(.90+.20*hair.x);
    // Where people walk it is rubbed pale and dusty.
    color=mix(color,color*.75+vec3(.050,.045,.038),.3*smoothstep(.45,.75,slow.y));
    color*=mix(1.,.45+.55*swell,hangs)*mix(1.,.62+.38*sqrt(full),stuffed);
    return Finish(color,(.0009*high+.0002*hair.y)*near+.020*swell*hangs+(.045*full+.012*slow.z)*stuffed,vec3(0.),.97,0.);
}

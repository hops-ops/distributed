// What a room may be painted with besides white and sage: cream, pale blue, clay and grey.
const ROLLED=array<vec3<f32>,4>(vec3(.770,.680,.500),vec3(.500,.555,.575),vec3(.560,.405,.310),vec3(.520,.520,.500));
// What is on and in the walls of a house, plasterboard and glass wool, and the
// sheep's wool on its floor.
fn lining(c:Cut,kind:i32)->Finish{
    if kind==11 && c.paint>19 {return canvas(c);}
    if kind==11 && c.paint==15 {return straw(c);}
    if kind==11 && c.paint==14 {return blind(c);}
    if kind==11 && c.paint>0 {return woven(c);}
    if kind==11 {return wool(c);}
    if c.paint==4 {return daub(c);}
    let q=c.own;
    // Old plaster is one coat.
    let slow=grains(select(q,c.place,c.paint==3),.45);
    var fuzz=vec3(.5);
    var look:Finish;
    if c.paint>0 && c.inside>.5 {
        // Paint from a roller: it stands in small round lumps.
        let nap=detail(c,q,.0046);
        look.color=select(vec3(.375,.440,.325),vec3(.770,.735,.650),c.paint!=2);
        if c.paint>4 {look.color=ROLLED[min(c.paint,8)-5];}
        // A ceiling is whiter than any wall.
        if c.paint==1 && abs(c.rise.z)>.5 {look.color=vec3(.800,.790,.765);}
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
    let torn=smoothstep(.10,.16,c.fresh+.10*(chalk.z-.5));
    var gypsum=vec3(.760,.755,.735)*(.84+.18*chalk.x+.10*fuzz.y);
    // Foam left small holes in it.
    gypsum*=1.-min(.45,260.*pocks(c,q,.0045,.75));
    let ply=mix(vec3(.610,.560,.470),vec3(.700,.670,.600),fuzz.y)*(.80+.32*fuzz.z);
    look.color=mix(look.color,ply,select(.9,0.,c.paint==3)*torn);
    look.color=mix(look.color,gypsum,smoothstep(.34,.56,c.fresh+.25*(chalk.y-.5)));
    look.relief+=c.fresh*(.0075*chalk.x+.0012*fuzz.x)*fine(c,.012);
    look.rough=mix(look.rough,.97,c.fresh);
    return look;
}
// Plaster in an old house was pressed between laths, thin strips of split wood
// that are nailed on level, and curls over them on their back. They stay on the
// wall when it falls, and leave their grain in the lime.
fn laths(c:Cut)->Finish{
    const PITCH:f32=.046;
    let fell=smoothstep(.04,.10,abs(c.place.y-c.level));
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
    // Where little came through one looks into the gap, and where much did it
    // broke off, and is clean there.
    lime=mix(lime*mix(.22,1.,smoothstep(.16,.42,lump.x)),vec3(.650,.625,.565)*(.74+.30*crumb.y+.16*lump.y),fell);
    let print=vec3(.560,.525,.460)*(.84+.16*grain.x+.10*crumb.x)*(1.-.12*smoothstep(.60,.80,grain.y));
    let strip=mix(wood,print,fell)*(1.-mix(.55,.22,fell)*(1.-smoothstep(0.,.0055,rim)));
    let bulge=.0080*sqrt(clamp(lump.x-.14,0.,1.))+.0009*crumb.x;
    return Finish(mix(lime,strip,bare),mix(bulge-.002*(1.-fell),.0012*grain.x+.0010*r.z*(1.-fell),bare)*fine(c,.02),vec3(0.),.95,0.);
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
        // Handfuls were cut at once, and no two of them end alike.
        let hand=grains(vec3(q.x*.05,q.yz),.015);
        let deep=smoothstep(.55,.25,hand.x);
        end*=(.62+.50*hand.y)*(1.-.55*deep)*mix(.80,1.,seen);
        return Finish(end,.006*ring*seen+.006*smoothstep(.30,.62,hand.x),vec3(0.),.95,0.);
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
// The blind of a window: stiff cotton, smooth but for some thicker threads, that
// never hangs quite flat and is yellow where the sun was on it.
fn blind(c:Cut)->Finish{
    let q=c.own;
    let slub=detail(c,vec3(q.x*.06,q.yz),.0016).x+detail(c,vec3(q.x,q.yz*.06),.0016).y-1.;
    let sway=grains(vec3(q.x,q.y,q.z*.25),.31);
    let old=grains(q,.45);
    sheer=.5;
    let color=mix(vec3(.735,.700,.600),vec3(.660,.590,.440),smoothstep(.35,.75,old.x));
    return Finish(color*(.93+.12*slub)*(.90+.14*sway.x),.0002*slub*fine(c,.003)+.012*sway.x,vec3(0.),.95,0.);
}
// A flat rug: each thread goes over one and under the next, and the rows are
// beaten close together. A curtain of the same hangs in round folds, no two alike,
// and over a cushion it is full in the middle and drawn in at its seams.
fn woven(c:Cut)->Finish{
    let q=c.own;
    let hangs=smoothstep(.7,.9,abs(c.rise.x));
    let sway=grains(vec3(q.x*.5,c.tone*31.,2.),.35)-.5;
    let fold=clamp(c.on.y/c.half.y+.7*sway.x,-1.,1.);
    // A wide one hangs almost flat, in soft waves that begin at its foot.
    let wide=c.half.y>.08;
    let wave=grains(vec3(q.x*.16,q.y,c.tone*31.),.13);
    let foot=mix(.45,1.,smoothstep(-c.half.x,c.half.x,-c.q.x*sign(c.rise.x)));
    let swell=select(sqrt(max(1.-fold*fold,.03)),1.-foot*smoothstep(.75,.25,wave.x),wide);
    let to=pow(min(abs(c.on)/c.half,vec2(1.)),vec2(4.));
    let full=(1.-to.x)*(1.-to.y);
    var stuffed=(1.-hangs)*(1.-smoothstep(.5,.9,c.up));
    let slow=grains(q*vec3(.35,1.,1.),.060);
    // Creases, where somebody sat, or as it was thrown there: narrow, and most of
    // the cloth is smooth.
    let bend=grains(q,.21);
    let valley=abs(grains(vec3(q.xy+.12*(bend.xy-.5),q.z)*vec3(.5,1.,1.),.17).x-.5);
    let creased=(1.-smoothstep(.0,.045,valley))*smoothstep(.55,.74,bend.z);
    let bent=.0012*(grains(q,.022).xy-.5);
    let at=(q.xy+bent)/vec2(.0062,.0034);
    let row=floor(at.y);
    let over=sin(3.14159*(at.x+row));
    let round_=sqrt(max(1.-pow(2.*fract(at.y)-1.,2.),0.));
    let near=fine(c,.0034);
    let high=round_*(.55+.45*over*over);
    let hair=detail(c,q*vec3(.3,1.,1.),.0008);
    var color=select(select(vec3(.110,.155,.250),vec3(.640,.560,.425),c.paint==2),vec3(.335,.058,.044),c.paint==1);
    if c.paint==4 {
        // Linen with some blue stripes near its ends.
        let line=abs(c.half.x-abs(c.q.x)-.045);
        color=mix(vec3(.650,.630,.570),vec3(.075,.130,.260),step(abs(line-.012),.0045)+step(line,.003));
    }
    if c.paint==5 {
        let on=abs(fract(c.own.xy/.118)-.5);
        let check=step(on,vec2(.17));
        color=mix(vec3(.420,.380,.300),vec3(.165,.190,.135),.5*(check.x+check.y));
        let line=step(abs(on-.36),vec2(.018));
        color=mix(color,vec3(.450,.120,.060),.75*max(line.x,line.y));
    }
    if c.paint==6 {color=vec3(.112,.108,.062)*(.8+.4*slow.y);}
    // Moss, ochre and grey.
    if c.paint==16 {color=vec3(.130,.165,.075);}
    if c.paint==17 {color=vec3(.420,.245,.060);}
    if c.paint==18 {color=vec3(.235,.235,.240);}
    if c.paint==9 {
        // A kilim: a border with teeth, and in it diamonds in steps.
        let edge=c.half-abs(c.q.xy);
        let in_=min(edge.x,edge.y);
        let k=fract(c.tone*5.3);
        let red=vec3(.300,.062,.040); let blue=vec3(.050,.075,.135); let sand=vec3(.560,.460,.310);
        let count=max(round(c.half.x*2./.42),1.);
        let cell=vec2((fract((c.q.x+c.half.x)/(2.*c.half.x)*count)-.5)*2.,c.q.y/max(c.half.y-.13,.1));
        let far=floor((abs(cell.x)+abs(cell.y))*9.)/9.;
        color=select(red,blue,k>.6);
        color=mix(color,sand,step(far,.93)*step(.78,far));
        color=mix(color,select(blue,red,k>.6),step(far,.70));
        color=mix(color,vec3(.470,.215,.065),step(far,.46));
        color=mix(color,sand,step(far,.25));
        let along=select(c.q.x,c.q.y,edge.x<edge.y);
        let tooth=abs(fract(along/.058)-.5)*.066;
        color=mix(color,sand,step(in_,.118));
        color=mix(color,select(blue,red,k>.6),step(in_,.062+tooth)*step(in_,.110));
        color=mix(color,vec3(.060,.045,.045),step(in_,.040));
        color*=.80+.35*roll(vec3(floor(c.q.y/.021),c.tone*91.,3.)).x;
    }
    // A pillow is full on top as well.
    let pillow=c.paint==10 && c.half.y>.15;
    if pillow {stuffed=1.;}
    if c.paint==10 {
        color=vec3(.690,.675,.630);
        // Curtains of it, thicker where they fold.
        sheer=.45*hangs*(.5+.5*swell);
    }
    // Rugs lie flat.
    let rumpled=(1.-hangs)*select(1.,0.,c.paint==8 || c.paint==9 || c.half.y<.02);
    if c.paint==11 {
        // Coarse sackcloth, in the folds that its weight gives it.
        let thread=sin(vec2(c.own.x+c.own.y,c.own.z)*vec2(1300.));
        let weave=mix(.5,.25*(thread.x*thread.y+1.)+.25*hair.x,fine(c,.0048));
        let sag=grains(vec3(c.own.xy,.30*c.own.z),.075);
        if c.face==4 {return food(tea(c));}
        let print=written(c,any_of(TEAS,c.tone),stands(c)-vec2(0.,-.02),.5,.060,.21,.07)*step(.25,hair.z);
        let jute=mix(vec3(.300,.225,.135),vec3(.560,.450,.300),.55*weave+.45*sag.x)*(.85+.25*slow.x);
        return Finish(mix(jute,vec3(.045,.040,.038),.75*print),.030*sag.x+.010*sag.y+.0009*weave*fine(c,.0048),vec3(0.),1.,0.);
    }
    if c.paint==13 {
        // Canvas over a floor, with drops of what was put on a wall.
        let drop=strewn(q,.050);
        color=mix(vec3(.560,.525,.440),vec3(.720,.710,.680),step(drop.x,.010*drop.y*drop.y));
    }
    if c.paint==12 {
        // Squares of old cloth, sewn together and quilted along their seams.
        const WIDE:f32=.165;
        let cell=floor(c.own.xy/WIDE);
        let r=roll(vec3(cell,5.));
        let within=abs(fract(c.own.xy/WIDE)-.5)*2.;
        let dyes=array<vec3<f32>,5>(vec3(.640,.610,.530),vec3(.110,.165,.270),vec3(.330,.090,.075),vec3(.250,.330,.360),vec3(.560,.440,.270));
        let which=select(i32(1.+r.x*3.99),0,(i32(cell.x+cell.y)&1)==0);
        let sprig=strewn(vec3(c.own.xy,r.y),.021);
        let dot_=(1.-smoothstep(.0030,.0045,sprig.x))*step(.35,r.z)*fine(c,.006);
        let puff=sqrt((1.-pow(within.x,4.))*(1.-pow(within.y,4.)));
        let sag=grains(c.own,.16);
        let cloth=mix(dyes[which],dyes[(which+3)%5],.55*dot_)*(.72+.30*puff)*(.88+.18*sag.x);
        return Finish(cloth*(.93+.14*hair.x),.0075*puff+.014*sag.x+.0002*hair.y,vec3(0.),.96,0.);
    }
    if c.face==4 {return food(tea(c));}
    if c.paint==7 {return leather(c);}
    if c.paint==8 {
        let border=min(c.half.x-abs(c.q.x),c.half.y-abs(c.q.y));
        color=mix(vec3(.330,.240,.140),vec3(.060,.052,.045),step(.035,border)*step(border,.060))*(.70+.6*hair.y);
    }
    // No two hanks took the dye alike.
    color*=.86+.20*roll(vec3(row,c.tone*91.,1.)).x*near+.12*slow.x;
    color*=mix(.82,.50+.55*high,near)*(.90+.20*hair.x);
    // Where people walk it is rubbed pale and dusty.
    color=mix(color,color*.75+vec3(.050,.045,.038),.3*smoothstep(.45,.75,slow.y));
    color*=1.-.13*rumpled*creased;
    color*=mix(1.,mix(select(.45,.70,wide),1.,swell),hangs)*mix(1.,.62+.38*sqrt(full),stuffed);
    return Finish(color,(.0009*high+.0002*hair.y)*near+.020*swell*hangs+(.045*full+.012*slow.z)*stuffed-.007*creased*rumpled,vec3(0.),.97,0.);
}
// Boots that somebody walks in: greased, creased where they bend, and pale at the
// toes.
fn leather(c:Cut)->Finish{
    let crease=grains(vec3(c.own.xy*.4,c.own.z),.012);
    let grit=detail(c,c.own,.0016);
    let sole=1.-smoothstep(.016,.019,c.low);
    var hide=mix(vec3(.130,.062,.030),vec3(.215,.115,.058),crease.x)*(.85+.3*grit.x);
    hide=mix(hide,vec3(.026,.022,.020),sole);
    return Finish(hide,.0010*crease.y*fine(c,.008)+.0022*sole,vec3(0.),mix(.42+.2*crease.z,.92,sole),0.);
}

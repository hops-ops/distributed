// Wood. A trunk is made of rings around its heart, and what one sees of a board
// is a cut through them: lines where it goes across them, arches where it only
// just touches one, and arcs on its ends. A branch is a knot, and the rings go
// around it.
struct Grain {
    // 1 in the dark wood of late summer.
    late:f32,
    // 1 in a knot, and how far from its middle, in parts of its size.
    knot:f32,
    core:f32,
    // How far the late wood stands out.
    ridge:f32,
    // Around the knot the wood is darker.
    halo:f32,
    // Fibres, fine and coarse, and slow changes along the board.
    fibre:vec3<f32>,
    streak:vec3<f32>,
};
// Paint of boards that have none: one that stands in the weather, and the sheets and
// beams whose nails give a little.
const GREY:i32=15;
const DECKING:i32=16;
// `q.x` runs along the grain. `heart` is where the middle of the trunk was, and
// `years` how many rings there are to a metre.
fn grain(c:Cut,q:vec3<f32>,heart:vec2<f32>,years:f32)->Grain{
    // Under paint it only shows from close by.
    if ((c.paint>0 && c.paint<4) || (c.paint>10 && c.paint!=GREY && c.paint!=DECKING)) && fine(c,.0065)<=0. {return Grain(.36,0.,9.,.36,0.,vec3(.5),vec3(.5));}
    var g:Grain;
    let sway=grains(vec3(q.x*.55+c.tone*40.,c.tone*17.,3.),1.)-.5;
    let pith=q.yz-heart-vec2(.050,.034)*sway.xy;
    var r=length(pith)+.008*q.x*(c.tone-.5);
    let wide=grains(vec3(c.own.x*.22,c.own.yz),.034);
    r+=.0060*(wide.x-.5);
    // The one branch that may have grown out of this stretch of the trunk.
    let i=floor(q.x/.58+c.tone*9.);
    let k=roll(vec3(i,c.tone*997.,7.));
    let size=.005+.011*k.y*k.y+.002*wide.y;
    let through=vec2((k.z-.5)*.13,0.);
    let out=normalize(vec3(.30,through-heart));
    let at=vec3(q.x-(i+.3+.4*k.y-c.tone*9.)*.58+.30*length(through-heart),q.yz-heart);
    // Joiners and floorers leave out the boards with knots.
    let far=select(9.,length(at-out*dot(at,out))/size,k.x<select(.40,.07,c.paint>3));
    r+=1.5*size*exp(-.22*far*far);
    g.knot=1.-smoothstep(.92,1.06,far);
    g.core=far;
    g.halo=exp(-.30*far*far)*(1.-g.knot);
    // How fast the rings go by on this face.
    let away=max(length(pith),1.e-4);
    let lean=select(select(1.,abs(pith.x)/away,c.face==2),abs(pith.y)/away,c.face==1);
    let blur=c.pixel*years*max(lean,.12);
    let year=r*years;
    let ring=fract(year);
    let strong=.55+.45*roll(vec3(floor(year),c.tone*31.,5.)).x;
    let sharp=max(.07,.8*blur);
    let grows=smoothstep(.22,.88,ring)*strong;
    g.late=mix(.36,grows*(1.-smoothstep(1.-sharp,1.,ring)),1.-smoothstep(.30,.75,blur));
    // Where it ends its color changes at once, but its ridge has worn round. As
    // narrow as a pixel, that would be a row of sparks.
    g.ridge=mix(.36,grows*(1.-smoothstep(1.-max(.24,3.*blur),1.,ring)),1.-smoothstep(.08,.26,blur));
    g.fibre=detail(c,vec3(c.own.x*.030,c.own.yz),.0014);
    g.streak=detail(c,vec3(c.own.x*.045,c.own.yz),.0065);
    return g;
}
fn heartwood(tone:f32,far:f32)->vec2<f32>{return (vec2(fract(tone*31.7),fract(tone*17.3))-.5)*far;}
// A saw leaves an edge that hurts, so a planer takes it off (m).
fn eased(c:Cut,r:f32)->f32{
    let e=clamp(1.-c.edge/r,0.,1.);
    return -r*(1.-sqrt(1.-.94*e*e))*fine(c,1.6*r);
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
// Oak, for old timbers as well: its colour, and how high it stands. Rings,
// checks and fibres each leave before they are finer than a pixel.
fn oak(c:Cut)->vec4<f32>{
    let q=c.own; let tone=c.tone;
    let near=fine(c,.0055);
    let mid=fine(c,.013);
    // Each came out of another part of its trunk.
    let heart=heartwood(tone,.34);
    let sway=vec2(stone_noise(vec3(q.x*.45,tone*40.,3.),60.),stone_noise(vec3(q.x*.45,9.,tone*40.),60.))-.5;
    let r=length(q.yz-heart-.05*sway)+.007*stone_noise(vec3(q.x*.5,q.yz)+tone*7.,420.);
    // A year is 5 mm, and what grew in summer is darker in some than in others.
    let year=r*200.;
    let ring=fract(year);
    // Its sharp end gets as wide as a pixel, and all of it leaves before two years are.
    let soft=clamp(200.*c.pixel,.05,.5);
    let late=(.30+.70*roll(vec3(floor(year),tone*31.,5.)).x)*smoothstep(.45,1.-soft,ring)*(1.-smoothstep(1.-soft,1.,ring))
        *(1.-smoothstep(.15,.45,200.*c.pixel));
    // Fibres and the checks that opened when it dried.
    let fibre=mix(.5,stone_noise(vec3(q.x*.030,q.yz)+tone*3.,5200.),near);
    let streak=mix(.5,stone_noise(vec3(q.x*.10,q.yz)+tone*5.,900.),fine(c,.040));
    let check=checks(c,heart)*(1.-c.fresh);
    let warm=mix(vec3(.245,.150,.082),vec3(.360,.235,.130),fract(tone*5.3));
    // Rain and sun turn it grey.
    let grey=mix(vec3(.215,.195,.170),vec3(.345,.320,.285),fract(tone*9.1));
    let worn=clamp(.34+.55*streak+.35*(fract(tone*3.9)-.5),0.,1.);
    var color=mix(warm,grey,mix(.55+.45*worn,.30*worn,c.inside))*(1.-.25*c.inside);
    // What looks at the sky turns to silver in a few years. It stays wet longest at
    // its lower end and below the next board, so it is dark there, and moss grows
    // where the sun does not dry it.
    let sky=smoothstep(.25,.6,c.up)*(1.-c.inside)*(1.-c.fresh);
    var moss=0.;
    if sky>0. {
        let slow=grains(vec3(q.x*.35,q.yz),.16);
        let silver=mix(vec3(.265,.258,.240),vec3(.455,.440,.408),clamp(.7*fract(tone*9.1)+.25*slow.x,0.,1.));
        color=mix(color,silver*(.80+.30*streak),(.80+.20*slow.y)*sky);
        let lap=exp(-max(2.*min(c.half.x,c.half.y)-c.low,0.)/.022);
        let wet=max(lap,exp(-c.low/.040))*(1.-smoothstep(.93,.99,c.up));
        color*=1.-(.30+.35*slow.z)*wet*sky;
        let shade=smoothstep(-.35,.45,-(vec4(frame[2],0.)*u.view).z);
        let tuft=grains(q,.028);
        moss=smoothstep(.62,.80,.50*slow.y+.30*tuft.x+.34*wet+.22*shade-.10)*mix(.25,1.,shade)*sky;
    }
    color=mix(color,vec3(.560,.385,.215)*(.82+.30*fibre),.88*c.fresh);
    color*=1.-.38*late*(1.-.7*sky);
    color*=.80+.24*fibre+.26*streak;
    color*=1.-.72*check;
    color=mix(color,mix(vec3(.050,.070,.020),vec3(.150,.185,.062),fibre*streak*2.),.88*moss);
    let relief=(.0022*late*(1.-.7*sky)+.0016*fibre)*near-.007*check+.010*c.fresh*stone_noise(vec3(q.x*.12,q.yz),2400.)*mid+.006*moss*fine(c,.02);
    return vec4(color,relief);
}
// Pine as it comes from the mill: pale where it grew in spring, orange where it
// grew in late summer.
fn pine(c:Cut,g:Grain)->vec4<f32>{
    let kind=fract(c.tone*5.3);
    var early=mix(vec3(.610,.475,.300),vec3(.580,.400,.262),kind*kind);
    early*=.90+.16*fract(c.tone*11.9);
    let late=mix(vec3(.450,.275,.130),vec3(.410,.220,.118),kind);
    var color=mix(early,late,.78*g.late);
    color*=1.+.16*(g.streak.x-.5)+.13*(g.fibre.x-.5);
    // Resin that ran along some fibres.
    color=mix(color,vec3(.470,.235,.080),.30*smoothstep(.72,.86,g.streak.y));
    color=mix(color,vec3(.500,.240,.085),.55*g.halo);
    var relief=(.00022*g.ridge+.00018*g.fibre.y)*fine(c,.004);
    // A branch has rings of its own, and dead bark around it.
    let rings=.5+.5*sin(g.core*19.+3.*g.streak.z);
    var knot=mix(vec3(.330,.150,.055),vec3(.200,.080,.030),rings);
    knot=mix(knot,vec3(.110,.055,.028),smoothstep(.70,.98,g.core)*step(.35,fract(c.tone*7.7)));
    knot*=1.-.6*(1.-smoothstep(.0,.22,g.core));
    color=mix(color,knot,g.knot);
    relief+=.0005*g.knot*fine(c,.01);
    if c.face==0 && c.paint!=GREY {
        // Its end: the saw tore the fibres, and it split where it dried.
        let turn=atan2(c.q.z-.5,c.q.y+.3);
        let split=smoothstep(.80,.88,grains(vec3(turn*9.,c.tone*30.,length(c.q.yz)*4.),.35).x)*fine(c,.003);
        color*=.86-.50*split;
        relief+=.0005*g.streak.x-.002*split;
    }
    return vec4(color,relief);
}
// The letters of two grade stamps, three dots wide and five high, a bit to a dot
// from the top left on: "S-P-F 2" over "S-DRY T" for a stud, and "APA CDX" over
// "19/32" for a sheet.
const LETTERS=array<u32,28>(31183u,448u,5103u,448u,4815u,0u,29671u,31183u,448u,15211u,23279u,9389u,0u,9367u,
    23530u,5103u,23530u,0u,25166u,15211u,23213u,0u,29850u,31215u,4772u,31207u,29671u,0u);
fn stamp(at:vec2<f32>,cell:f32,sheet:bool)->f32{
    let p=at/cell;
    let i=floor(p/vec2(4.,7.));
    let w=floor(p-i*vec2(4.,7.));
    if i.x<0. || i.x>6. || i.y<0. || i.y>1. || w.x>2. || w.y>4. {return 0.;}
    let which=u32(i.x+7.*i.y)+select(0u,14u,sheet);
    return f32((LETTERS[which]>>u32(w.x+3.*w.y))&1u);
}
// What carpenters and mills leave on a board that nobody will see.
fn marks(c:Cut,sheet:bool)->f32{
    if c.face!=2 || c.half.x<.4 || fine(c,.004)<=0. {return 0.;}
    let r=roll(vec3(c.tone*991.,3.,c.tone*313.));
    let worn=.35+.65*smoothstep(.35,.6,stone_noise(c.own,9000.));
    // It reads the right way round on every face.
    let way=vec2(sign(determinant(frame)),-1.)*sign(r.y-.5);
    let print=stamp((c.on-vec2((r.x-.5)*c.half.x,-.018))*way,select(.0024,.0046,sheet),sheet)*step(.35,r.z)*fine(c,.004);
    let line=(1.-smoothstep(.0004,.0004+c.pixel,abs(c.on.x-(r.y-.5)*1.4*c.half.x-.02*c.on.y)))*fine(c,.0016);
    return max(.62*print*worn,.45*line*worn);
}
// Heads of nails in rows `gap` apart, from the ends on: how much of one, and
// how far below one (m), or a lot.
fn nails(c:Cut,gap:f32,high:f32,size:f32)->vec2<f32>{
    let x=c.on.x+c.half.x-.022;
    let last=2.*c.half.x-.044;
    let to=min(abs(x-gap*round(x/gap)),abs(x-last));
    let up=c.low-high;
    let head=1.-smoothstep(size-.5*c.pixel,size+.5*c.pixel+.0004,length(vec2(to,up)));
    let run=(1.-smoothstep(.002,.005,to))*step(up,0.);
    return vec2(head*fine(c,1.6*size),run*exp(up*9.)*fine(c,.008));
}
// What shop fronts are painted with: green, ochre, black and olive.
const STREET=array<vec3<f32>,4>(vec3(.035,.085,.060),vec3(.480,.270,.075),vec3(.035,.036,.040),vec3(.130,.140,.070));
// The boards that lap on a house, from 32 on, and its doors, shutters and cabinets, from 40
// on: cream, butter, sage, slate blue, dove grey, charcoal, green and oxblood.
const COATS=array<vec3<f32>,8>(vec3(.640,.560,.400),vec3(.620,.430,.150),vec3(.300,.355,.245),vec3(.125,.185,.245),vec3(.420,.420,.405),vec3(.060,.063,.068),vec3(.045,.100,.062),vec3(.230,.040,.030));
// A coat of paint on a board. Rain and hands wear it off where it stands out.
fn painted(c:Cut,wood:vec4<f32>,g:Grain)->Finish{
    var coat=vec3(.755,.745,.700);
    if c.paint==2 {coat=mix(vec3(.262,.066,.040),vec3(.338,.094,.058),fract(c.tone*5.3));}
    if c.paint==3 {coat=vec3(.082,.128,.168);}
    if c.paint>10 {coat=STREET[min(c.paint,14)-11];}
    if c.paint/16==2 {coat=COATS[c.paint%8]*(.95+.10*fract(c.tone*5.3));}
    let laps=c.paint==2 || c.paint/8==4;
    // 114 mm of a board that laps can be seen. Before that is as fine as two pixels, what
    // its edges do becomes what they do on average, or a wall would have waves.
    let rows=select(1.,fine(c,.05),laps);
    let out=1.-c.inside;
    let brush=detail(c,vec3(c.own.x*.02,c.own.yz),.0026);
    let blot=grains(vec3(c.own.x*.35,c.own.yz),.090);
    // Within the house it stays even.
    var color=coat*(1.+mix(.05,.14,out)*(brush.x-.5))*(1.+mix(.04,.22,out)*(blot.x-.5));
    // Old paint turns to chalk in the sun. Rain washes it off, but not right
    // below a lap or the eaves.
    var dry=smoothstep(1.4,2.7,c.high);
    if laps {dry=max(dry,mix(.34,smoothstep(.055,.095,c.low),rows));}
    color=mix(color,color*.80+vec3(.045,.043,.041),out*(.12+.26*dry+.45*smoothstep(.45,.80,blot.y)));
    color*=1.-mix(.03,.10,out)*g.late*fine(c,.005);
    let rim=1.-smoothstep(.001,.007,c.edge);
    let foot=mix(.12,exp(-max(c.low,0.)/.014),rows);
    let flake=detail(c,vec3(c.own.x*.25,c.own.yz),.011);
    // It comes off where a board has stayed wet, not everywhere.
    var weak=0.;
    if out>0. {weak=smoothstep(.50,.78,grains(c.own*vec3(.5,1.,1.),.30).y)*out;}
    // And first at edges, and low down, where boots kick it.
    let hit=.05*rim+out*(.16*foot+.05*rim+.10*exp(-c.high/.20)-.045);
    let thin=.27*flake.x+.17*flake.y+.33*blot.z+.13*g.fibre.x+.10*g.late+.12*weak+hit-.012;
    let bare=smoothstep(.735,.760,thin)*fine(c,.03);
    // Bare wood outside turns grey.
    let grey=vec3(.370,.335,.285)*(.72+.56*g.fibre.x)*(1.-.30*g.late);
    color=mix(color,mix(wood.rgb*.85,grey,.80*out),bare);
    var relief=.00016*brush.y*fine(c,.003)+.4*wood.a-.0004*bare*fine(c,.01);
    if out>.5 {
        color*=1.-.22*foot;
        // Rain throws earth up at the foot of a wall.
        color=mix(color,vec3(.105,.090,.062),.55*exp(-c.high/.16)*(.4+.8*blot.x));
        if laps && c.face==2 && c.half.y<.08 {
            // A board of a wall: the lap above keeps the light off, and dirt gathers below it.
            color*=1.-mix(.095,.20*smoothstep(.070,.110,c.low)+.55*smoothstep(.094,.112,c.low),rows);
            let nail=nails(c,.4064,.028,.0036);
            color=mix(color,color*.72,nail.x);
            relief+=.0007*nail.x;
            color=mix(color,vec3(.120,.040,.018),.35*nail.y*step(.4,roll(vec3(floor(c.on.x*2.46),c.tone*99.,1.)).x));
        }
    }
    return Finish(color,relief,vec3(0.),mix(mix(.34,.60,out*(.4+blot.y)),.80,bare),0.);
}
// Sawn lumber, plywood and squared oak.
fn lumber(c:Cut,kind:i32)->Finish{
    if kind==2 {
        var wood=oak(c);
        if c.paint==GREY {wood=silvered(c,wood);}
        let seam=line(c,.0015,nearest(c,0.));
        return Finish(wood.rgb*(1.-.5*seam),wood.a-.002*seam,vec3(0.),.80,0.);
    }
    if c.paint==8 {return firewood(c);}
    if c.paint==9 {return charred(c);}
    // A log has its heart in the middle.
    let log=c.half.y>40.;
    let heart=heartwood(c.tone,select(.20,.03,log));
    let g=grain(c,c.q,heart,select(240.,190.,c.paint==4));
    var wood=pine(c,g);
    if kind==9 {wood=veneer(c,g);}
    var look=Finish(wood.rgb,wood.a,vec3(0.),.72,0.);
    // All that are counted from 32 on are coats of paint.
    switch select(c.paint,1,c.paint/16==2) {
        case 0,DECKING: {
            look.color*=1.-.85*marks(c,kind==9);
            if kind==9 && c.face==2 {
                let nail=nails(c,.1524,.010,.0035);
                look.color=mix(look.color,vec3(.20,.19,.18),.8*nail.x);
            }
        }
        case 1,2,3,11,12,13,14: {look=painted(c,wood,g);}
        case GREY: {look=greyed(c,wood,g,heart);}
        case 4,6: {
            // Oiled, and walked on.
            let k=fract(c.tone*5.3);
            var board=mix(vec3(.400,.232,.112),vec3(.500,.312,.162),k);
            board*=.93+.14*fract(c.tone*23.7);
            board*=mix(1.,.62,.80*g.late)*(1.+.30*(g.streak.x-.5)+.22*(g.fibre.x-.5));
            board=mix(board,board*vec3(.42,.34,.28)*(.8+.5*fract(g.core*3.)),g.knot);
            let worn=smoothstep(.45,.75,g.streak.z);
            let scratch=smoothstep(.80,.86,detail(c,vec3(c.own.x*.10+c.own.y*.02,c.own.yz),.0016).z);
            board=mix(board,board*1.10+.012,.5*worn+.5*scratch);
            // Foot traffic scuffs the oil even between the visible scratches.
            // Keep the broad reflection of the sky without a mirror of the sun.
            look=Finish(board,.4*wood.a,vec3(0.),.465+.115*worn+.05*g.fibre.x+.12*scratch,0.);
        }
        case 7: {
            // A split log: bark at its back, and else as the axe left it.
            let bark=select(0.,1.,c.face==2 && c.q.z>0.);
            let rift=strewn(vec3(c.own.x*.22,c.own.yz),.011);
            let torn=grains(vec3(c.own.x*.05,c.own.yz),.0045);
            let pale=wood.rgb*(.62+.40*torn.x)*mix(1.,.80,g.late);
            let rind=mix(vec3(.050,.040,.032),vec3(.185,.150,.115),rift.x/.011*.8)*(.7+.6*torn.y);
            look=Finish(mix(pale,rind,bark),mix(.0022*torn.x*fine(c,.006),.007*rift.x/.011*fine(c,.010),bark),vec3(0.),.93,0.);
        }
        default: {
            // Stained like cherry and waxed, or brown and dull from age.
            let old=f32(c.paint==10);
            var board=mix(vec3(.205,.088,.041),vec3(.285,.130,.064),fract(c.tone*5.3));
            let dull=mix(vec3(.330,.268,.190),vec3(.165,.112,.070),c.inside);
            board=mix(board,dull*(.62+.70*fract(c.tone*5.3)),old);
            board*=mix(1.10,.68,.85*g.late)*(1.+.40*(g.streak.x-.5)+.30*(g.fibre.x-.5));
            board=mix(board,board*.35,g.knot);
            let worn=(1.-smoothstep(.0008,.0045,c.edge+.004*(g.streak.y-.4)))*fine(c,.004);
            board=mix(board,vec3(.420,.230,.120),.50*worn);
            look=Finish(board,.3*wood.a,vec3(0.),.18+.14*g.streak.z+.2*worn+.4*old,0.);
            if old>0. && c.inside<1. {
                // In the weather it is as dark and cracked as the beams, black where
                // the nails bleed, and its foot is rotten from splashed earth.
                let beam=oak(c);
                let slow=grains(vec3(c.own.x*.10,c.own.yz),.026);
                var rained=beam.rgb*mix(vec3(.62,.60,.60),vec3(1.12,1.08,1.02),slow.x);
                rained*=1.-.30*smoothstep(.50,.80,slow.y);
                rained=mix(rained,vec3(.075,.062,.044),.70*exp(-c.high/.20)*(.4+.8*slow.z));
                look.color=mix(rained,look.color,c.inside);
                look.relief=mix(beam.a,look.relief,c.inside);
                look.rough=mix(.86,look.rough,c.inside);
            }
        }
    }
    // Boards never meet without a line of shade.
    let seam=line(c,select(.0007,.0012,c.paint==4),nearest(c,0.));
    look.color*=1.-select(.45,.65,c.paint==4)*seam;
    look.relief+=eased(c,select(.0026,.0012,kind==9 || c.paint==4));
    // Where it broke the fibres stand out, pale and of many lengths.
    if c.fresh>.01 {
        let torn=grains(vec3(c.own.x*.07,c.own.yz),.0052);
        let hair=detail(c,vec3(c.own.x*.05,c.own.yz),.0016);
        let pale=mix(vec3(.500,.330,.175),vec3(.790,.640,.440),smoothstep(.12,.50,torn.x))*(.74+.50*hair.x);
        look.color=mix(look.color,pale,.95*c.fresh);
        look.relief+=(.0060*torn.x*fine(c,.012)+.0012*hair.x*fine(c,.004))*c.fresh;
        look.rough=mix(look.rough,.88,c.fresh);
    }
    return look;
}
// A log in its bark: ridges that part and meet again, and deep furrows between them.
// Some were split, and show pale wood on one side. On its ends the heart is darker, and
// it cracked from there as it dried.
fn firewood(c:Cut)->Finish{
    let q=c.own;
    let g=grain(c,c.q,vec2(0.),330.);
    let wood=pine(c,g);
    let far=length(c.q.yz);
    let turn=atan2(c.q.z,c.q.y);
    let slow=grains(q,.055);
    let tone=fract(c.tone*vec3(7.3,13.7,23.9));
    if c.face==0 {
        // To the outside of the bark, which is not even.
        let rim=(1.-length(c.on/c.half))*min(c.half.x,c.half.y)+.005*(grains(q,.016).x-.5);
        // Fat years and lean ones, which one still sees where the rings are too fine.
        let years=grains(vec3(far+.004*(slow.z-.5),c.tone*30.,2.),.0062);
        var end=mix(wood.rgb*.92,vec3(.440,.385,.300),.55+.35*tone.x*slow.x);
        end*=mix(vec3(.74,.63,.55),vec3(1.08),smoothstep(.35,.62,far/(far+rim)+.10*(slow.y-.5)));
        end*=(.80+.40*years.x)*(.80+.40*slow.y);
        // It cracks from the outside in. Few of the cracks are wide, and few reach the heart.
        let part=turn*1.27324+.5*(slow.z-.5)+c.tone*50.;
        let r=roll(vec3(floor(part),c.tone*997.,23.));
        let bend=.16*(grains(vec3(far*.8,part,c.tone*9.),.012).x-.5);
        let aside=abs(fract(part)-.15-.7*r.x+bend)*far/1.27324;
        let wide=(.0004+.0034*r.y*r.y)*smoothstep(.0,.035,far-.55*r.z*min(c.half.x,c.half.y));
        let crack=1.-smoothstep(wide,wide+.0006+.7*c.pixel,aside);
        end*=1.-.86*crack*min(1.,2.*wide/max(c.pixel,.0001));
        // The bark around it, and dirt.
        end=mix(vec3(.075,.056,.042)*(.7+.8*slow.z),end,smoothstep(.0062,.0074+c.pixel,rim));
        return Finish(end,wood.a-.004*crack*fine(c,.006),vec3(0.),.9,0.);
    }
    // Long plates with furrows between them, and scales on those.
    let bent=q+vec3(.030,.007,.007)*(slow-.5);
    let plate=cracked(bent*vec3(13.,58.,58.));
    let flake=detail(c,vec3(q.x*.35,q.yz),.0042);
    let gap=plate.x/58.+.0016*(flake.x-.5);
    let high=smoothstep(.0002,.0042,gap);
    let top=mix(vec3(.142,.104,.076),vec3(.250,.222,.188),.55*plate.y+.45*slow.y);
    var color=mix(vec3(.036,.027,.021),top*(.72+.56*flake.y),high);
    color*=.84+.32*plate.z;
    let side=abs(fract((turn+c.tone*40.)/6.2832)-.5)*2.;
    let bare=smoothstep(.0,.03,side-.70-.05*(plate.w-.5))*step(.45,tone.y);
    let split=mix(wood.rgb,vec3(.400,.310,.210),.4)*(.75+.35*slow.x+.25*g.fibre.x);
    color=mix(color,split,bare);
    color=mix(color,wood.rgb*1.05,.9*c.fresh);
    let relief=mix((.0050+.0020*plate.w)*high+.0012*flake.x,.0020*g.fibre.x,bare)*fine(c,.010);
    return Finish(color,relief,vec3(0.),.95,0.);
}
// A log in a fire: it cracks along the grain and square across it. It is brightest down
// in the cracks, glows a dull red where the wind gets to it, and grey ash stays on top.
fn charred(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.075);
    let mid=grains(q,.013);
    let grit=detail(c,q,.0028);
    let lump=cracked((q+.013*(mid-.5))*vec3(24.,42.,42.));
    let gap=max(lump.x/42.+.0022*(grit.x-.5),0.);
    let heat=smoothstep(.36,.70,.75*slow.x+.25*mid.y+.06-.22*c.up);
    let bared=1.-smoothstep(.0006,.0030,gap);
    var ash=smoothstep(.36,.66,.42*slow.y+.22*lump.z+.36*grit.y+.16*c.up)*(1.-bared);
    ash*=smoothstep(0.,.35,1.-heat);
    let color=mix(vec3(.013,.011,.010)*(.5+grit.z),vec3(.250,.238,.225)*(.55+.7*grit.z),.75*ash);
    // It is hottest down in a crack, and the skin of a lump has cooled.
    let warm=exp(-gap/mix(.0100,.0022,fine(c,.005)))*(.72+.5*mid.z)+.30*lump.w*(.6+.8*grit.y);
    shines=smoulders(heat*min(warm,1.1))*(1.-.7*ash);
    return Finish(color*(1.-.6*bared),.0035*smoothstep(0.,.006,gap)*fine(c,.008)+.0007*grit.z,vec3(0.),.95,0.);
}
// Plywood: a sheet peeled off a turning trunk follows one ring for long, so its
// grain wanders in wide flames. On an edge one sees the sheets that cross.
fn veneer(c:Cut,g:Grain)->vec4<f32>{
    let k=fract(c.tone*5.3);
    if c.face!=2 && c.fresh<.5 {
        let ply=c.q.z/.0024+.5;
        let across=step(.5,fract(.5*floor(ply)));
        let glue=1.-smoothstep(.0,.16,min(fract(ply),1.-fract(ply)));
        var edge=mix(vec3(.600,.420,.240),vec3(.330,.200,.105),across)*(.80+.40*g.fibre.x);
        edge*=1.-.55*glue;
        return vec4(mix(vec3(.440,.295,.160),edge,fine(c,.0030)),.0003*g.fibre.y*across*fine(c,.003));
    }
    let slow=grains(vec3(c.own.x*.24,c.own.y,c.tone*9.),.15);
    let mid=grains(vec3(c.own.x*.16,c.own.y,c.tone*9.+3.),.040);
    let year=slow.x*12.+mid.x*1.6+4.*c.q.y;
    let ring=fract(year);
    let late=smoothstep(.10,.90,ring)*(1.-smoothstep(.90,1.,ring))*(.5+.5*roll(vec3(floor(year),k*31.,2.)).x);
    var color=mix(vec3(.640,.440,.245),vec3(.690,.515,.320),k);
    color=mix(color,vec3(.450,.245,.110),.55*late);
    color*=1.+.18*(g.streak.x-.5)+.20*(g.fibre.x-.5);
    color*=.94+.12*slow.y;
    // Lathe checks: short splits along the grain.
    let check=smoothstep(.80,.90,detail(c,vec3(c.own.x*.06,c.own.yz),.0022).y);
    color*=1.-.30*check;
    // Where a knot fell out, the mill set a boat of sound wood in.
    let cell=floor(c.own.xy/vec2(.62,.41));
    let r=roll(vec3(cell,c.tone*77.));
    let to=(c.own.xy/vec2(.62,.41)-cell-.25-.5*r.xy)*vec2(.62,.41);
    let boat=abs(to.y)-.021*(1.-pow(min(abs(to.x)/.052,1.),2.));
    if r.z<.42 {
        color=mix(color,vec3(.660,.480,.290)*(.86+.28*g.fibre.y),1.-smoothstep(-.0005,.0005+c.pixel,boat));
        color*=1.-.55*(1.-smoothstep(.0004,.0010+c.pixel,abs(boat)))*step(abs(to.x),.053)*fine(c,.004);
    }
    return vec4(color,(.00025*late+.0002*g.fibre.y)*fine(c,.004)-.0004*check);
}

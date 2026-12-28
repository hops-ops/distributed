// Concrete with bars in it, blocks of cinders, and rolled steel: what a small
// factory was built of, after it stood empty for long.

// Where a coat has come off, from 0 to 1: no blobs of one size, but large patches
// with ragged edges and small ones around them.
fn ragged(c:Cut,q:vec3<f32>,size:f32)->vec3<f32>{
    let far=.44*grains(q,size)+.27*grains(q.yzx,.37*size)+.18*detail(c,q.zxy,.13*size)+.11*detail(c,q,.045*size);
    return clamp(.5+1.7*(far-.5),vec3(0.),vec3(1.));
}
// Rust, from what has just begun over brown to black scale.
fn rusty(q:vec3<f32>,c:Cut,old:f32)->vec3<f32>{
    let slow=grains(q,.060);
    let mid=detail(c,q.zxy,.013);
    let grit=detail(c,q.yzx,.0032);
    let young=mix(vec3(.300,.142,.070),vec3(.215,.092,.046),slow.x);
    let scale=mix(vec3(.112,.058,.040),vec3(.068,.044,.036),slow.y);
    return mix(young,scale,clamp(old+.6*(slow.z-.5)+.5*(mid.x-.5)+.3*(grit.x-.5),0.,1.))*(.72+.28*mid.y+.28*grit.y);
}
// How gravel and cement look where concrete broke: colour, and how far it
// stands out.
fn gravel(c:Cut,q:vec3<f32>)->vec4<f32>{
    let sand=detail(c,q.zxy,.0022);
    let lump=grains(q,.07);
    let large=strewn(q,.034);
    let small=strewn(q.yzx+3.,.015);
    let much=.0125*(.55+.6*large.y);
    let pebble=1.-smoothstep(much-.0012-.3*c.pixel,much+.0012+.3*c.pixel,large.x+.004*(lump.y-.5));
    let grain=(1.-smoothstep(.0035,.0050,small.x))*(1.-pebble)*fine(c,.008);
    var stone=mix(vec3(.150,.148,.150),vec3(.330,.300,.260),large.z);
    stone=mix(stone,vec3(.450,.420,.370),step(.80,large.w));
    var color=vec3(.400,.388,.360)*(.70+.35*sand.x+.25*lump.x);
    color=mix(color,vec3(.250,.240,.225)+.18*small.y,.7*grain);
    color=mix(color,stone*(.85+.3*sand.y),.88*pebble);
    return vec4(color,.012*lump.z+.005*pebble+.002*grain+.0008*sand.x);
}
fn poured(c:Cut)->Finish{
    let q=c.own;
    if c.paint==1 && c.face==2 && c.up>-.5 {return trowelled(c);}
    let slow=grains(q,.16);
    let dent=detail(c,q.yzx,.016);
    let sand=detail(c,q.zxy,.0022);
    let out=1.-c.inside;
    var color=mix(vec3(.440,.432,.408),vec3(.570,.556,.520),.6*slow.x+.4*c.tone);
    // The boards of its form ran along it. Each left its own grey, its grain and
    // its knots, and a fin of cement where the next one began.
    let wide=.105;
    let across=(c.on.y+c.half.y)/wide;
    let end=step(.5,f32(c.face));
    let long=floor((c.on.x+7.*roll(vec3(floor(across),floor(c.tone*91.),1.)).x)/2.4);
    let plank=roll(vec3(floor(across),floor(c.tone*91.),long+3.));
    let gap=min(fract(across),1.-fract(across))*wide;
    let grain=detail(c,vec3(c.on.x*.035+9.*plank.z,c.on.y,c.tone*7.),.0042);
    let stripe=grains(vec3(c.on.x*.06+5.*plank.y,c.on.y,c.tone*5.),.018);
    color*=mix(1.,.89+.20*plank.x+.10*(stripe.x-.5)+.16*(grain.x-.5),end);
    let fin=covers(c,gap,.0022)*step(.35,plank.y)*end;
    let step_=.0022*(plank.x-.5)*end;
    color*=1.-.20*fin;
    // What was poured in one day ends in a wavering line, with stones that no
    // cement ran around.
    let wave=c.level+.030*(grains(vec3(c.place.x+c.place.z,0.,c.tone),.35).x-.5);
    let day=.93+.31*c.tone;
    let off=(fract(wave/day)-.5)*day;
    let upright=1.-smoothstep(.2,.6,c.up);
    let cold=covers(c,off,.003)*upright;
    let nest=smoothstep(.80,.92,slow.z+.22*exp(-abs(off)/.05)*step(off,0.)+.12*(dent.z-.5))*upright;
    color*=1.-.35*cold;
    // Bubbles rose along the form.
    let hole=pocks(c,q,.034,.8);
    color*=1.+.20*(sand.x-.5)+.18*(dent.x-.5);
    color*=1.-min(.55,190.*hole);
    // Wires went through it, and held the boards together.
    let tie=vec2((fract(c.on.x/.62+.5*c.tone)-.5)*.62,abs(c.on.y)-.5*c.half.y);
    let bolt=length(tie);
    let plug=(1.-smoothstep(.0075,.0095,bolt))*end*step(.06,c.half.y)*step(.5,roll(vec3(floor(c.on.x/.62+.5*c.tone),sign(c.on.y),c.tone*53.)).x);
    color*=1.-.62*plug;
    // Water ran down it: dirt, lime, and rust from the bars.
    let run=grains(vec3(c.place.x+c.place.z,.10*c.place.y,c.place.x-c.place.z),.070);
    let far=ragged(c,c.place*vec3(1.,.6,1.),1.1);
    color*=1.-.30*smoothstep(.50,.85,far.x)*(.6+.4*dent.y)*mix(.5,1.,out);
    let run_=soot(c);
    color*=1.-.50*run_;
    color=mix(color,vec3(.600,.585,.545),.40*smoothstep(.55,.90,.4*run.y+.6*far.y));
    // Where they rust they crack what covers them, a hand in from each edge.
    let bar=abs(abs(c.on.y)-c.half.y+.045+.016*(grains(q,.10).y-.5));
    let bad=smoothstep(.56,.70,grains(vec3(c.on.x,c.tone*31.,sign(c.on.y)),.55).x)*end*step(.09,c.half.y)*step(.3,c.half.x);
    let crack=covers(c,bar,.0011)*bad;
    let bleed=bad*exp(-bar/.020)*smoothstep(.25,.75,run.z+.35*(dent.z-.5));
    let drip=smoothstep(.66,.90,.5*run.z+.5*far.z)*.40*mix(.4,1.,out)+.8*bleed+.55*step(.7,plank.z)*exp(-max(-tie.x,0.)/.10)*(1.-smoothstep(.006,.014,abs(tie.y)))*upright*end;
    color=mix(color,color*vec3(.98,.68,.44),clamp(drip,0.,.85));
    color*=1.-.7*crack;
    let seam=joint(c,.0014)*step(.5,f32(c.face));
    var relief=.0022*slow.y+.0007*dent.y+.0005*grain.x*end+.0002*sand.x+.0015*fin*fine(c,.004)+step_-hole-.012*plug-.0020*cold-.0015*crack-.002*seam;
    // Limewash inside, and a darker coat below.
    let washed=washes(c,color,dent.x,.10,run_);
    color=washed.rgb;
    relief+=.0009*washed.a*fine(c,.006);
    // Where it broke gravel shows. An old break is stained by the bars.
    let broke=max(max(c.fresh,f32(c.face==3)),.65*nest);
    if broke>0. {
        let core=gravel(c,q);
        let stain=f32(c.face==3)*(1.-c.fresh)*smoothstep(.35,.70,.6*slow.x+.4*run.z);
        let dirt=mix(vec3(1.),vec3(.78,.74,.68),1.-c.fresh);
        color=mix(color,mix(core.rgb*dirt,core.rgb*vec3(1.0,.58,.32),.7*stain),.95*broke);
        relief=mix(relief,core.w,broke);
    }
    return Finish(color,relief,vec3(0.),.93,0.);
}
// Lime on the walls of a room, which peels: white above, and over it a coat of
// oil paint as high as a chest, that hides the dirt of hands. Its flakes leave
// the lime, or take that with them.
fn washes(c:Cut,bare:vec3<f32>,grit:f32,worn:f32,run:f32)->vec4<f32>{
    let on=c.inside*(1.-c.fresh)*(1.-f32(c.face==3))*(1.-smoothstep(.5,.8,c.up));
    if on<=0. {return vec4(bare,0.);}
    let far=ragged(c,c.place,.85);
    let near=ragged(c,c.own+5.,.24);
    // It lets go first where water rises, and where it hangs on an edge.
    let foot=exp(-max(c.high,0.)/.16);
    let hold=.62*far.x+.38*near.x-.24*foot-.10*(1.-smoothstep(0.,.02,c.edge))-worn;
    let lime=smoothstep(.125,.150,hold);
    let line=c.high-1.42-.004*(near.y-.5);
    let below=1.-smoothstep(-.5*c.pixel-.001,.5*c.pixel+.001,line);
    let oil=below*smoothstep(.235,.250,hold+.16*(near.z-.5));
    var coat=vec3(.600,.590,.545)*(.84+.16*far.y+.10*(grit-.5));
    // Soot and steam went up, water brought rust, and dirt gathers at the foot.
    coat*=(1.-.34*smoothstep(.45,.95,far.z))*(1.-.42*run);
    coat=mix(coat,coat*vec3(.96,.80,.58),.55*smoothstep(.62,.95,.5*far.z+.5*near.y));
    let green=mix(vec3(.105,.160,.128),vec3(.150,.205,.160),far.y)*(.86+.2*grit);
    coat=mix(coat,green*(1.-.25*smoothstep(.4,.9,far.z)),oil);
    coat=mix(coat,vec3(.050,.042,.036),covers(c,line,.012)*smoothstep(.2,.3,hold));
    coat*=1.-.45*foot*near.z;
    // Its edge stands off, and throws a line of shade.
    let lip=(1.-smoothstep(.0,.045,abs(hold-.118)))*(1.-lime)+.6*below*(1.-smoothstep(.0,.03,abs(hold+.16*(near.z-.5)-.230)))*(1.-oil);
    return vec4(mix(bare*(1.-.35*lip*fine(c,.01)),coat*(1.-.25*lip*fine(c,.01)),.94*lime*on),lime*on);
}
// A floor that was smoothed with steel, walked on, and drained of oil on.
fn trowelled(c:Cut)->Finish{
    let q=c.place;
    let slow=grains(q,.75);
    let lump=grains(q,.13);
    let dent=detail(c,q.yzx,.018);
    let sand=detail(c,q.zxy,.0024);
    var color=mix(vec3(.225,.215,.195),vec3(.330,.318,.290),.55*slow.x+.45*lump.x);
    color*=.86+.18*dent.x+.14*sand.x;
    // Arcs of the trowel.
    let hub=strewn(q,1.1);
    let arc=.5+.5*sin(hub.x*150.+9.*lump.y);
    color*=1.-.05*arc*fine(c,.03)*c.inside*smoothstep(.45,.75,lump.z);
    // Oil went into it below machines and where a car stood, drop by drop.
    let pool=strewn(q+vec3(.3,0.,.7),1.7);
    let size=.10+.42*pool.y*pool.y;
    let far=pool.x+.22*(lump.y-.5)+.05*(dent.y-.5);
    let soaked=(1.-smoothstep(size*.55,size,far))*step(.25,pool.z)*c.inside;
    let drop=strewn(q,.16);
    let drops=(1.-smoothstep(.010+.020*drop.y,.014+.024*drop.y,drop.x))*step(.55,drop.z)*(1.-smoothstep(size,size+.55,far))*c.inside;
    let oil=max(soaked*(.70+.3*slow.y),.75*drops);
    color=mix(color,vec3(.040,.036,.032),.86*oil);
    // Rust where scrap lay, dust that was trodden in, and a few long cracks.
    let far_=ragged(c,q,.9);
    color=mix(color,color*vec3(1.00,.74,.52),.55*smoothstep(.66,.92,far_.x));
    color=mix(color,vec3(.330,.300,.255),.45*smoothstep(.55,.90,far_.y)*(1.-oil));
    // Earth that was carried in and never swept out, with grit on it.
    let earth=smoothstep(.66,.74,.7*far_.z+.3*ragged(c,q+9.,2.6).x+.10*(sand.x-.5))*c.inside;
    let crumb=strewn(q,.021);
    let grain=(1.-smoothstep(.002+.004*crumb.y,.003+.005*crumb.y,crumb.x))*fine(c,.010);
    color=mix(color,mix(vec3(.105,.082,.060),vec3(.170,.138,.104),dent.y)*(.75+.5*sand.y),.82*earth);
    color=mix(color,vec3(.270,.250,.220)*(.6+.8*crumb.z),grain*(.25+.6*earth)*step(.45,crumb.w));
    let bend=grains(q,.34)-.5; let shake=detail(c,q,.05)-.5;
    let line=abs(grains(q+.10*bend+.012*shake,3.1).x-.5)*3.1*.45;
    let crack=covers(c,line,.0012)*step(.03,fract(line*9.7));
    color*=1.-.62*crack;
    // Each field was poured against a lath that is gone.
    let seam=joint(c,.0045+.002*(lump.x-.5));
    color*=1.-.72*seam;
    color=mix(color,gravel(c,c.own).rgb,.95*c.fresh);
    let relief=.0012*lump.y+.0005*dent.y+.0002*sand.y+earth*(.003*lump.z+.0012*dent.z)+.002*grain*step(.45,crumb.w)-.004*seam*(1.-earth)-.0015*crack+.012*c.fresh*lump.x;
    return Finish(color,relief,vec3(0.),mix(mix(.80,.62,smoothstep(.4,.7,slow.x)),.24+.12*dent.x,oil),0.);
}
// Pressed of cinders and little cement: open like a sponge, and never painted
// outside.
fn cinder(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.09);
    let grit=detail(c,q,.0065);
    let sand=detail(c,q.zxy,.0026);
    let place=grains(c.place,1.4);
    let rough_edge=.004*(slow.x-.5)+.003*(grit.x-.5);
    let bed=mortar(c,.0055+rough_edge,mix(.002,.007,place.x),.006);
    var color=mix(vec3(.390,.384,.368),vec3(.510,.498,.468),.35*slow.y+.65*fract(c.tone*7.3));
    color*=.70+.38*grit.y+.24*sand.x;
    let open=pocks(c,q,.011,.9)+.6*pocks(c,q.yzx,.0052,.8);
    color*=1.-min(.62,260.*open);
    color=mix(color,vec3(.100,.085,.075),.7*step(.86,grit.z)*fine(c,.006));
    var lime=vec3(.480,.468,.432)*(.80+.24*slow.z+.28*(sand.y-.5));
    let smear=(1.-bed.fill)*(1.-smoothstep(.0,.007,bed.edge+.016*(slow.x-.3)))*fine(c,.008);
    color=mix(color,lime,max(bed.fill,.5*smear)*(1.-c.fresh));
    let far=ragged(c,c.place*vec3(1.,.6,1.),1.3);
    color*=1.-.30*smoothstep(.50,.90,far.x)*(1.-.5*c.inside);
    color=mix(color,color*vec3(1.00,.76,.54),.45*smoothstep(.60,.95,far.y)*(1.-c.inside));
    let run=soot(c);
    color*=1.-.55*run;
    let coat=washes(c,color,grit.x,-.04,run);
    color=coat.rgb;
    color=mix(color,vec3(.300,.290,.270)*(.6+.5*grit.x+.3*sand.x),.92*c.fresh);
    let relief=.0030*slow.x+.0016*grit.x+.0006*sand.x-open*(1.-.5*coat.a);
    return Finish(color,(relief+c.fresh*(.010*slow.y+.004*grit.y))*(1.-bed.fill)+bed.relief*(1.-c.fresh)+.0006*grit.x*bed.fill,vec3(0.),.95,0.);
}
fn steel(c:Cut)->Finish{
    if c.paint==2 {return zinc(c);}
    let q=c.own;
    let slow=grains(q,.075);
    let patch_=grains(q.zxy,.021);
    let grit=detail(c,q.yzx,.0030);
    let out=1.-c.inside;
    let near=1.-smoothstep(.0,.012,c.edge);
    // How far the coat has come off: more in the weather, at edges, and of what
    // is slim.
    let far=ragged(c,q,.34);
    let slim=1.-smoothstep(.02,.06,c.half.y);
    let worn=.80*far.x+.12*out+.16*near+.24*slim;
    var bare=1.;
    var coat=vec3(0.);
    if c.paint==1 {
        bare=smoothstep(.60,.64,worn);
        coat=mix(vec3(.110,.160,.128),vec3(.160,.215,.172),.6*slow.y+.4*c.tone);
        // Chalky where the sun was on it.
        coat=mix(coat,vec3(.270,.300,.262),.45*out*far.y);
    } else if c.paint==3 {
        bare=smoothstep(.52,.66,worn);
        coat=mix(vec3(.170,.074,.054),vec3(.125,.066,.052),slow.y);
        coat=mix(coat,vec3(.120,.116,.110),.55*smoothstep(.4,.8,far.y));
    }
    if c.paint==5 {
        // A bar out of concrete, with its ribs, and with cement still on it.
        let rib=smoothstep(.55,.95,.5+.5*cos(c.on.x*785.+3.*c.on.y/.01))*fine(c,.008);
        let crust=smoothstep(.62,.68,.6*patch_.y+.4*slow.y);
        let bar=mix(rusty(q,c,.35+.3*slow.x)*(.8+.3*rib),vec3(.310,.300,.275)*(.8+.3*grit.x),.8*crust);
        return Finish(bar,.0012*rib+.0009*crust*grit.y,vec3(0.),.92,.1*(1.-crust));
    }
    if c.paint==4 {
        // Kept bright by hands and oil, until nobody came any more.
        let film=smoothstep(.50,.72,.6*slow.x+.4*patch_.x);
        let shine=mix(vec3(.300,.295,.285)*(.8+.3*grit.x),rusty(q,c,.5),.75*film);
        return Finish(shine,.0003*grit.y+eased(c,.001),vec3(0.),mix(.30,.85,film),.85*(1.-film));
    }
    let metal_=rusty(q,c,.25+.5*c.inside+.3*slow.y);
    let halo=smoothstep(.50,.60,worn)*(1.-bare);
    coat=mix(coat,coat*vec3(1.35,.95,.66),.6*halo)*(.88+.22*grit.y);
    var color=mix(coat,metal_,bare);
    var relief=.0007*(1.-bare)+.0009*patch_.y*bare+.0005*grit.x*bare;
    var rough_=mix(.55+.25*slow.y,.94,bare);
    // Heads of the rivets on a plate, in two rows.
    if c.paint==3 && c.face==2 && c.half.y>.09 && c.half.x<.40 {
        let at=vec2((fract(c.on.x/.075)-.5)*.075,abs(c.on.y)-c.half.y+.036);
        let head=length(at)/.0135;
        let dome=sqrt(max(1.-head*head,0.))*step(abs(c.on.x),c.half.x-.02);
        relief+=.0085*dome*fine(c,.02);
        color*=1.-.45*(1.-smoothstep(1.,1.45,head))*step(1.,head);
    }
    // Dust lies on what looks up.
    color=mix(color,vec3(.235,.215,.185),.50*smoothstep(.5,.9,c.up)*(.5+.5*slow.z));
    let bright=smoothstep(.35,.8,c.fresh);
    color=mix(color,vec3(.330,.325,.320)*(.7+.5*grit.x),.85*bright);
    relief+=.0014*bright*grit.y+eased(c,.0014);
    return Finish(color,relief,vec3(0.),mix(rough_,.38,bright),.75*bright);
}
// A drum in what colour it once had, or the enamel of a lamp (12): green, and
// white below.
fn barrel(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.11);
    let rag=grains(q.yzx,.028);
    let grit=detail(c,q.zxy,.0032);
    if c.paint==12 {
        let below=smoothstep(.004,.010,c.low)*f32(c.face<2);
        var coat=mix(vec3(.620,.610,.570),vec3(.030,.075,.052),max(below,step(.05,c.up)));
        let chip=smoothstep(.70,.74,.55*rag.x+.25*slow.x+.35*exp(-c.low/.012));
        coat=mix(coat*(.85+.2*slow.y),rusty(q,c,.6),chip);
        return Finish(coat,-.0006*chip,vec3(0.),mix(.16+.12*slow.z,.92,chip),0.);
    }
    var coat=vec3(.046,.082,.125);
    if c.paint==14 {coat=vec3(.215,.052,.034);}
    if c.paint==15 {coat=vec3(.250,.205,.085);}
    // Rolled over yards, by its ribs, and left in the rain.
    let foot=exp(-c.low/.10);
    let rub=smoothstep(.40,.95,grains(vec3(0.,c.high,c.tone*7.),.05).x);
    let worn=.72*ragged(c,q,.30).x+.22*foot+.10*(1.-c.inside)+.10*rub+.16*c.up;
    let bare=smoothstep(.60,.63,worn);
    let run=grains(vec3(q.x*.05+q.y,q.z,c.tone),.03);
    var color=coat*(.75+.35*slow.z+.20*(run.x-.5));
    color=mix(color,vec3(.240,.220,.185),.30*smoothstep(.45,.75,slow.y));
    color=mix(color,color*vec3(1.6,.80,.45),.7*smoothstep(.48,.60,worn)*(1.-bare));
    color=mix(color,rusty(q,c,.2+.5*slow.z),bare);
    // Oil by the bung.
    color*=1.-.6*smoothstep(.55,.70,slow.z+.3*rag.y)*smoothstep(.5,.9,c.up);
    color=mix(color,vec3(.330,.325,.320),.8*c.fresh);
    return Finish(color,.0007*rag.y*bare+.0004*grit.x*bare,vec3(0.),mix(.46+.2*slow.x,.93,bare),0.);
}
// Corrugated sheets, dipped in zinc. It wears off the crests and where two lie
// on each other, and rust eats on from there with a sharp edge.
fn zinc(c:Cut)->Finish{
    let q=c.own;
    let wave=.0759;
    let slow=ragged(c,vec3(c.q.x*.40+17.*c.tone,c.q.y,c.tone*11.),.26);
    let rag=grains(vec3(q.x*.55,q.y,q.z),.034);
    let grit=detail(c,q.yzx,.0036);
    // The lower end of each sheet, and the one that lies below another one.
    let ends=.34*exp(-max(c.half.x+c.q.x,0.)/.22)+.22*exp(-max(c.half.x-c.q.x,0.)/.12);
    let crest=.5+.5*cos(6.28318*(c.on.y+c.half.y)/wave);
    let age=.12+.50*fract(c.tone*6.7);
    let worn=.62*slow.x+.10*rag.x+.10*(1.-crest)*slow.y+.42*age+ends+.05-.12*c.inside;
    let edge=.05+.4*c.pixel;
    let rust=smoothstep(.66-edge,.66+edge,worn);
    // Crystals of the zinc, white bloom, and the dirt that ran down.
    let flake=strewn(q,.017);
    var color=mix(vec3(.300,.318,.330),vec3(.430,.450,.460),.5*slow.z+.5*rag.z);
    color*=1.+.16*(flake.y-.5)*fine(c,.02);
    color=mix(color,vec3(.600,.590,.555),.50*smoothstep(.555,.655,worn));
    color=mix(color,vec3(.400,.300,.190),.60*smoothstep(.560,.658,worn));
    let run=grains(vec3(c.q.x*.06,c.q.y,c.tone*3.),.030);
    color*=1.-.35*smoothstep(.45,.75,run.x)*(1.-.5*crest);
    var red=rusty(vec3(q.x*.45,q.yz),c,.10+.75*smoothstep(.80,1.15,worn)+.25*c.inside);
    red*=1.-.30*smoothstep(.45,.75,run.y);
    color=mix(color,red,rust);
    // Nails through the crests, each with a washer, and what ran from it.
    let row=(fract(c.q.x/.93+.5*c.tone)-.5)*.93;
    let nail=vec2(row,(fract((c.on.y+c.half.y)/(3.*wave)+.5)-.5)*3.*wave);
    let head=length(nail);
    let washer=1.-smoothstep(.0085,.0100,head);
    color=mix(color,vec3(.085,.060,.048),.85*washer*(1.-c.inside));
    let trail=exp(-max(-nail.x,0.)/.09)*step(nail.x,0.)*(1.-smoothstep(.003,.009,abs(nail.y)));
    color=mix(color,vec3(.240,.090,.035),.6*trail*(1.-washer));
    // Soot of the stove below the roof.
    color*=1.-.35*c.inside*slow.y;
    let fresh=smoothstep(.3,.8,c.fresh);
    color=mix(color,vec3(.360,.365,.370),.7*fresh);
    let relief=.0009*rust*rag.y+.0005*rust*grit.x+.0016*washer*(1.-c.inside)-.0004*(1.-rust);
    return Finish(color,relief,vec3(0.),mix(.42+.20*slow.z+.1*(1.-crest),.95,rust),.22*(1.-rust)*(1.-.7*c.inside));
}

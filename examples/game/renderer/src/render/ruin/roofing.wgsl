// Slates, fired tiles and shingles of asphalt. Moss starts at their lower edges,
// where water hangs.
fn roofing(cut:Cut,kind:i32)->Finish{
    if kind==15 {return shingle(cut);}
    var c=cut;
    var mouth=vec4(0.,0.,0.,1.);
    if kind==14 && c.paint==1 && max(c.half.x,c.half.y)<1. {mouth=look_into(&c);}
    let q=c.own;
    let slow=grains(q,.10);
    let spot=detail(c,q,.021);
    let grit=detail(c,q,.0021);
    let k=vec3(fract(c.tone*5.3),fract(c.tone*17.9),fract(c.tone*41.3));
    let out=1.-c.inside;
    var look:Finish;
    if kind==13 {
        // It was split by hand, so its face is wavy, and here and there a thin
        // sheet of it is missing.
        let sheet=grains(vec3(q.x*.45,q.yz),.075);
        let lost=smoothstep(.0,.045,sheet.x-.60+.12*(spot.x-.5));
        let vein=grains(vec3(q.x*.25,q.yz),.009);
        look.color=mix(vec3(.080,.090,.102),vec3(.170,.182,.194),k.x*k.x);
        look.color=mix(look.color,vec3(.120,.090,.105),step(.86,k.y));
        look.color=mix(look.color,vec3(.095,.118,.098),step(.86,k.z));
        look.color*=(.78+.22*slow.x+.16*grit.x+.10*vein.x)*(1.-.10*lost);
        look.relief=-.0009*lost*fine(c,.006)+.0011*sheet.y+.0004*vein.y*fine(c,.008)+.00012*grit.y;
        look.rough=.36+.16*slow.y;
        // Its edges were struck off with a knife, and flaked.
        let flake=1.-smoothstep(.0,.0050,c.edge-.016*spot.y*spot.z*vein.z*2.);
        look.relief-=.0030*flake*fine(c,.006);
        look.color=mix(look.color,vec3(.200,.212,.222)*(.7+.6*grit.z),.5*flake*fine(c,.006));
    } else {
        look.color=mix(vec3(.300,.150,.092),vec3(.470,.290,.190),k.x);
        look.color=mix(look.color,vec3(.215,.110,.074),.8*step(.78,k.y));
        // Sand of the mould, and where flames licked it.
        look.color*=.80+.26*slow.x+.26*(grit.x-.5)+.16*(spot.x-.5);
        look.color=mix(look.color,vec3(.170,.085,.060),.34*smoothstep(.55,.95,slow.y+.25*k.z));
        // Clay is rough, so dust and dead lichen stay on it, on some more than
        // on others.
        look.color=mix(look.color,vec3(.215,.190,.150),out*mix(.15,.60,k.z)*smoothstep(.30,.65,.6*slow.y+.4*spot.y));
        look.relief=.0008*grit.y*fine(c,.003)+.0006*spot.y;
        // It sagged a little when it dried.
        if c.face==2 && c.half.y<1. {look.relief-=.055*c.on.y*c.on.y;}
        look.rough=.88;
        look.relief+=eased(c,.004);
        if c.paint==1 && k.y>.4 {
            // It was dipped into a cream glaze, and held by its foot.
            let dipped=smoothstep(.012,.016,c.low+.010*(slow.y-.5)+.004*(spot.x-.5));
            let glaze=mix(vec3(.520,.420,.270),vec3(.640,.570,.430),k.z)*(.86+.22*slow.z+.08*spot.y);
            look.color=mix(look.color,glaze,.94*dipped);
            look.rough=mix(look.rough,.24,dipped);
        }
    }
    // Years of rain: soot, and crusts that grow in rings.
    look.color=mix(look.color,vec3(.055,.052,.046),select(.26,.45,kind==14)*out*smoothstep(.42,.76,.6*slow.z+.5*spot.z));
    let crust=lichen(c,q,.16*smoothstep(.35,.75,slow.x));
    look.color=mix(look.color,crust.rgb,.60*crust.a*fine(c,.02));
    look=weathered(c,look,slow,spot,grit);
    look.color*=mouth.w;
    look.tilt+=mouth.xyz;
    return look;
}
// The mouth of a cup, a bowl or a pot is a flat face. What shows there is where
// the eye meets the inside behind it: that place, how it leans, and how much
// light gets down to it. A narrow one has a straight wall, a wide one is round.
fn look_into(c:ptr<function,Cut>)->vec4<f32>{
    let rim=(*c).half.x;
    let on=(*c).on; let eye=(*c).eye;
    (*c).half=vec2(50.);
    (*c).edge=rim-length(on);
    let wide=rim-max(.0040,.075*rim);
    if length(on)>wide || (*c).fresh>.01 || eye.z<.01 {return vec4(0.,0.,0.,1.);}
    let high=2.*abs((*c).q[(*c).face]);
    let deep=.88*high;
    let share=dot(on,on)/(wide*wide)-1.;
    let turn=dot(on,-eye.xy)/(wide*wide);
    let flat_=dot(eye.xy,eye.xy)/(wide*wide);
    var far:f32; var n:vec3<f32>; var light:f32;
    if high>1.1*rim {
        far=(sqrt(max(turn*turn-flat_*share,0.))-turn)/max(flat_,1.e-6);
        let foot=deep/eye.z;
        n=select(vec3((eye.xy*far-on)/wide,.05),vec3(0.,0.,1.),foot<far);
        far=min(far,foot);
        light=.95*exp(-.75*far*eye.z/wide);
    } else {
        let b=eye.z+2.*deep*turn;
        far=-2.*deep*share/(b+sqrt(max(b*b-4.*deep*deep*flat_*share,0.)));
        n=vec3((eye.xy*far-on)*2.*deep/(wide*wide),1.);
        light=1.-.45*far*eye.z/deep;
    }
    (*c).own+=vec3(-eye.xy*far,eye.z*far);
    (*c).edge=50.;
    let leans=frame*normalize(n)-frame[2];
    return vec4((vec4(leans,0.)*u.view).xyz,light);
}
// Moss at the lower edge and in the joints, and a fresh break.
fn weathered(c:Cut,dry:Finish,slow:vec3<f32>,spot:vec3<f32>,grit:vec3<f32>)->Finish{
    var look=dry;
    let damp=1.-smoothstep(.0,.050,min(c.low,2.2*c.edge));
    let moss=smoothstep(.70,.86,.62*slow.z+.30*spot.y+.34*damp)*(1.-c.inside)*(1.-c.fresh);
    look.color=mix(look.color,mix(vec3(.036,.050,.014),vec3(.125,.150,.040),spot.x*.6+grit.x*.5),.90*moss);
    look.relief+=moss*(.0035*spot.x+.0016*grit.x)*fine(c,.012);
    look.rough=mix(look.rough,.97,moss);
    look.color*=1.-.55*joint(c,.0010);
    look.color=mix(look.color,dry.color*1.35+.025,.75*c.fresh);
    look.relief+=.004*c.fresh*spot.x;
    look.rough=mix(look.rough,.85,c.fresh);
    return look;
}
// A strip of felt and asphalt with crushed stone on it. Two slots part what
// shows of it into three tabs, and in them lies the strip below.
const TAB:f32=.305;
fn shingle(c:Cut)->Finish{
    let q=c.own;
    let part=c.q.x/TAB;
    let slot=abs(fract(part)-.5)*TAB;
    let to=.5*TAB-slot;
    let tab=roll(vec3(floor(part+.5),c.tone*991.,2.));
    let slow=grains(q,.14);
    // Each grain is a chip of rock, of one of a few colours.
    let near=fine(c,.0022);
    var grain=vec4(.0009,.5,.5,.5);
    if near>0. {grain=strewn(q,.0017);}
    var stone=mix(vec3(.055,.045,.038),vec3(.200,.160,.120),grain.z);
    stone=mix(stone,vec3(.400,.330,.250),step(.84,grain.y));
    stone=mix(stone,vec3(.200,.112,.068),step(.76,grain.w));
    stone*=1.15-.45*grain.x/.0017;
    let mean=vec3(.148,.120,.092);
    var color=mix(mean,stone,near)*(.70+.50*tab.x)*(.86+.28*slow.x);
    // Blends of the factory: some tabs are browner, and shade is printed on.
    color*=mix(vec3(1.),vec3(1.16,1.,.84),tab.y);
    let print=smoothstep(.35,.75,grains(vec3(q.x*.5,q.yz),.032).x);
    color*=.86+.22*print;
    // Where it has lost its grains the asphalt shows.
    let bald=smoothstep(.72,.95,.5*slow.y+.5*grain.y)*.6;
    color=mix(color,vec3(.028,.027,.027),bald);
    let down=step(c.low,.127)*step(1.5,f32(c.face));
    let slit=covers(c,to,.0045)*down;
    let rim=min(c.edge,select(50.,max(to-.0045,0.),down>.5));
    color*=1.-.50*(1.-smoothstep(.0,.0030+.5*c.pixel,rim))*min(1.,.006/c.pixel);
    color=mix(color,color*.30,slit);
    var relief=.0007*(1.-grain.x/.0017)*near*(1.-bald)-.0030*slit*fine(c,.006);
    if c.face!=2 {color=vec3(.030,.028,.027)*(.8+.5*grain.y);}
    // It curls a little.
    relief+=.0016*slow.z;
    let look=Finish(color,relief,vec3(0.),.95,0.);
    return weathered(c,look,slow,detail(c,q,.021),grain.yzw);
}

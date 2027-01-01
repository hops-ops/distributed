// What stands about in a room: glazed clay, tin, paper, food and leaves.
//
// Where a place is on what stood upright: from its front to the right around it,
// or along the face of a box, and up from its middle (m).
fn stands(c:Cut)->vec2<f32>{
    let up=dot(c.q,c.rise);
    var level=select(select(c.q.xy,c.q.xz,c.rise.y>.5),c.q.yz,c.rise.x>.5);
    if c.half.x>9. || c.half.y>9. {return vec2(-atan2(level.x,level.y)*length(level),up);}
    level=select(select(c.q.xy,c.q.xz,c.face==1),c.q.yz,c.face==0);
    let first=select(c.rise.x,c.rise.y,c.face==0);
    return vec2(reads()*select(level.x,-level.y,first>.5),up);
}
// 1 where the sides of a face run to the right and up, and -1 where one would
// read them in a mirror.
fn reads()->f32{return sign(determinant(frame));}
// One of the texts under a name (letters.rs).
fn any_of(texts:vec2<i32>,tone:f32)->i32{return texts.x+i32(fract(tone*97.3)*f32(texts.y));}
// Ink of a text whose begin (0), middle (.5) or end (1) is `at`. Its letters are so high (m),
// or lower where it would get longer than `long`, and the strokes `pen` times that to either
// side.
fn written(c:Cut,text:i32,at:vec2<f32>,part:f32,high:f32,long:f32,pen:f32)->f32{
    let count=f32(TEXTS[text][0]);
    let tall=min(high,long/(.8*count));
    let x=at.x/(.8*tall)+part*count;
    if x<0. || x>=count || abs(at.y)>.6*tall {return 0.;}
    let i=i32(x);
    let code=(TEXTS[text][1+i/5]>>u32(6*(i%5)))&63u;
    let seen=fine(c,.30*tall);
    if code==0u {return 0.;}
    if seen<=0. {return 5.*pen;}
    let on=vec2((fract(x)-.5)*.8,at.y/tall);
    let glyph=GLYPHS[code];
    var far=1.;
    for(var k=0u;k<8u;k++){
        let ends=(glyph[k/4u]>>(8u*(k%4u)))&255u;
        if ends==0u {break;}
        let a=corner_of(ends>>4u);
        let way=corner_of(ends&15u)-a;
        far=min(far,length(on-a-way*clamp(dot(on-a,way)/max(dot(way,way),1.e-4),0.,1.)));
    }
    return mix(5.*pen,covers(c,far*tall,pen*tall),seen);
}
// One of the points between which strokes run: three to a row, from the foot up.
fn corner_of(point:u32)->vec2<f32>{return vec2(f32(point%3u)-1.,f32(point/3u)-2.)*.25;}
// Print too small to read: ink of a line of letters so high (m) and so long, around the
// middle of `at`.
fn letters(c:Cut,at:vec2<f32>,high:f32,long:f32,line:f32)->f32{
    let x=at.x/(.78*high);
    let on=vec2(fract(x)*1.28,at.y/high+.5);
    let within=step(0.,on.y)*step(on.y,1.)*step(abs(at.x),.5*long);
    if within<=0. {return 0.;}
    // Each has a stem, and bars and a shorter stem where the lot says so.
    let r=roll(vec3(floor(x),line+floor(c.tone*99.),1.));
    let bars=step(vec3(.55,.35,.45),fract(r*5.7));
    let half=select(bars.x,bars.z,on.y<.5)*bars.y;
    var ink=max(step(on.x,.24),step(.62,on.x)*max(half,step(.80,r.x)));
    ink=max(ink,dot(bars,step(abs(on.y-vec3(.93,.50,.07)),vec3(.07))));
    ink*=step(on.x,.86);
    let word=step(.17,r.y);
    return mix(.42,ink,fine(c,.30*high))*word;
}
// Glazes ran while they were hot: thin and brown over an edge, thick at the foot,
// and the ring that a pot stood on is bare.
// White glass around a lamp. It scatters what falls on it, so it has no dark side.
fn opal(c:Cut)->Finish{
    let on=evening();
    shines=mix(vec3(.16,.158,.150)*climate.sun.w,vec3(1.10,.80,.46)*(.7+2.*pow(max(c.eye.z,0.),4.)),on);
    return Finish(vec3(.640,.630,.600)*(1.-.8*on),0.,vec3(0.),.08,0.);
}
// Red clay under black gloss: a key pattern in a band where it is widest, two
// lines below that, and rays from the foot.
fn attic(c:Cut,clay:vec3<f32>)->vec4<f32>{
    let tall=c.low+c.below;
    let band=.15*tall;
    let at=vec2(stands(c).x,c.low-.47*tall);
    let cell=band/8.;
    let soft=fine(c,cell);
    let to=vec2(at.x/cell,at.y/cell-1.);
    var bare=step(0.,at.y)*step(at.y,band);
    var key=array<i32,6>(63,1,29,21,17,31);
    if to.y>=0. && to.y<6. {
        let ink=f32((key[i32(to.y)]>>u32(floor(fract(to.x/6.)*6.)))&1);
        bare=mix(.42,1.-ink,soft);
    }
    bare=max(bare,covers(c,abs(c.low-.41*tall),.0035));
    bare=max(bare,covers(c,abs(c.low-.38*tall),.0018));
    let ray=abs(fract(at.x/(.09*tall))-.5)*.09*tall;
    bare=max(bare,covers(c,ray,.030*tall*(1.-smoothstep(.06*tall,.24*tall,c.low))-.0005)*step(c.low,.24*tall));
    return vec4(mix(vec3(.020,.017,.016),clay,bare),bare);
}
fn ceramic(c:Cut)->Finish{
    let q=c.own;
    let kind=c.paint%8;
    // China that is white all through, and as even as it came out of its mould.
    let white=kind==7;
    let slow=select(grains(q,.045),vec3(.5),white);
    let grit=detail(c,q,.0012);
    let bare=mix(vec3(.420,.215,.125),vec3(.600,.410,.270),.6*fract(c.tone*5.3)+.4*slow.y)*(.86+.28*grit.x);
    if c.face==4 {
        // Tea, or soil.
        if c.paint/8==1 {return Finish(vec3(.165,.062,.018),0.,vec3(0.),.05,0.);}
        let crumb=strewn(q,.0085);
        return Finish(vec3(.060,.042,.030)*(.5+1.1*crumb.y),.004*crumb.y*fine(c,.008),vec3(0.),.96,0.);
    }
    var glaze=vec3(.730,.690,.590);
    if kind==2 {glaze=vec3(.040,.085,.200);}
    if kind==3 {glaze=vec3(.215,.315,.235);}
    if kind==4 {glaze=vec3(.440,.420,.375);}
    if white {glaze=vec3(.800,.795,.770);}
    let speck=strewn(q,.0075);
    glaze*=.92+.14*slow.x;
    glaze=mix(glaze,vec3(.130,.080,.045),.75*step(.62,speck.w)*(1.-smoothstep(.0003,.0010,speck.x))*fine(c,.0016)*select(1.,0.,white||kind==2));
    let thin=1.-smoothstep(.0006,.0028,c.edge+.0012*(slow.y-.5));
    glaze=mix(glaze,bare*.75,select(.62,0.,white)*thin*fine(c,.003));
    // Stoneware was only dipped.
    let line=select(.0035,.30*(c.low+c.below)+.006*(slow.z-.5),kind==4);
    let dry=select(max(select(0.,1.-smoothstep(line,line+.0012+c.pixel,c.low),c.low<9.),step(4.5,f32(kind))),0.,white);
    let color=mix(glaze,bare,dry);
    var look=Finish(color,.00025*slow.z*(1.-dry)-.0004*dry+.0001*grit.y,vec3(0.),mix(.10+.06*slow.z,.86,dry),0.);
    if kind==6 {
        let paint=attic(c,vec3(.470,.190,.085)*(.80+.4*slow.y));
        look=Finish(paint.xyz,.0001*grit.y,vec3(0.),mix(.20+.10*slow.z,.62,paint.w),0.);
    }
    return Finish(mix(look.color,vec3(.760,.700,.610)*(.85+.3*grit.x),c.fresh),look.relief+.0012*grit.z*c.fresh,vec3(0.),mix(look.rough,.9,c.fresh),0.);
}
// Polished or brushed. The lines of a brush run level, so what a face mirrors is
// drawn out up and down.
fn bright(c:Cut)->Finish{
    let up=dot(c.own,c.rise);
    let lines=grains(vec3(up*1.,(c.own-up*c.rise).xy*.02),.0011);
    let hand=grains(c.own,.052);
    let near=fine(c,.0022);
    let brushed=step(f32(c.paint),3.5);
    brush=brushed*(2.*mix(.5,lines.z,near)-1.);
    var color=vec3(.480,.478,.470);
    var rub=.32;
    if c.paint==4 {color=vec3(.870,.875,.880); rub=.04+.03*hand.x;}
    if c.paint==5 {color=vec3(.690,.545,.300); rub=.20+.03*hand.x;}
    if c.paint==6 {color=vec3(.790,.430,.280); rub=.18+.03*hand.x;}
    color*=1.-.14*brushed*(lines.x-.5)*near;
    // Brass and copper go dull and brown where nobody rubs them.
    let old=step(4.5,f32(c.paint));
    let dull=old*(.35*hand.y+.65*(1.-smoothstep(.0,.012,c.edge+.006*(hand.z-.5))));
    color=mix(color,color*vec3(.52,.44,.36),.55*dull);
    color*=1.-.55*(1.-smoothstep(.0,.0012,c.edge))*fine(c,.002);
    var high=0.;
    if c.paint==5 && min(c.half.x,c.half.y)>.05 && c.half.x<9. {
        // Cast with scrolls in a frame, as old tills are, and black in its depths.
        let in_=c.edge;
        let place=(c.on+c.half)/.052;
        let to=fract(place)-.5;
        let way=1.-2.*f32((i32(floor(place.x))+i32(floor(place.y)))&1);
        let scroll=.5+.5*sin(34.*length(to)+way*2.*atan2(to.y,to.x));
        high=mix(1.,smoothstep(.25,.65,scroll),step(.026,in_));
        high*=1.-(1.-smoothstep(.0016,.0030,abs(in_-.021)));
        color*=mix(1.,mix(.34,1.06,high),fine(c,.006));
    }
    return Finish(color,.0016*high*fine(c,.004)+.00003*brushed*lines.y*near+eased(c,.0016),vec3(0.),rub+.3*c.fresh,1.);
}
// The clock follows the shared day, including the hands on the Guild Hall.
fn dial(surface:Cut)->Finish{
    var c=surface;
    let tower=c.half.x>.55 && c.face==2;
    let scale=select(1.,.14/c.half.x,tower);
    c.pixel*=scale;
    let on=c.q.xy*scale;
    let far=length(on);
    let turn=atan2(on.x,on.y)/6.2831853;
    let solar_hour=climate.lamps.y;
    var ink=0.;
    let hour=abs(fract(turn*12.+.5)-.5)*far*.5236;
    let minute=abs(fract(turn*60.+.5)-.5)*far*.10472;
    ink=max(ink,covers(c,hour,.0022)*step(.108,far)*step(far,.126));
    ink=max(ink,.8*covers(c,minute,.0007)*step(.118,far)*step(far,.126));
    for(var k=0;k<2;k++){
        let a=6.2831853*fract(solar_hour*select(1./12.,1.,k==1));
        let way=vec2(sin(a),cos(a));
        let along=dot(on,way);
        ink=max(ink,covers(c,dot(on,vec2(way.y,-way.x)),select(.0032,.0022,k==1))*step(-.018,along)*step(along,select(.070,.104,k==1)));
    }
    ink=max(ink,1.-smoothstep(.0055,.0065,far));
    let rim=smoothstep(.1285,.1295,far);
    let shade=1.-.20*smoothstep(.1165,.1285,far);
    if tower {
        let enamel=vec3(.021,.068,.077);
        let brass=vec3(.92,.56,.19);
        let hour_mark=1.-smoothstep(.002,.002+c.pixel,abs(fract(turn*4.+.5)-.5)*far*1.5708);
        ink=max(ink,hour_mark*step(.097,far)*step(far,.122));
        let trim=covers(c,far-.130,.0036);
        let paper=vec3(.9,.805,.555)*shade;
        let color=mix(mix(mix(paper,enamel,ink),enamel,rim),brass,trim);
        shines=vec3(1.,.62,.24)*(.08+.9*evening())*(1.-ink)*(1.-rim);
        return Finish(color,.006*trim,vec3(0.),.32,trim*.71);
    }
    let color=mix(mix(vec3(.760,.745,.690)*shade,vec3(.018),ink),vec3(.026,.026,.028),max(rim,step(f32(c.face),1.5)));
    return Finish(color,.006*rim,vec3(0.),.24,0.);
}
// Lacquered tin with a label at its front, and bands of gold.
fn lacquer(c:Cut)->Finish{
    let kind=c.paint-8;
    let hand=grains(c.own,.040);
    if c.face==4 {
        // Joint compound, as the knife left it.
        let swirl=grains(c.own*vec3(1.,.4,1.)+.03*(hand-.5),.028);
        return Finish(vec3(.690,.680,.650)*(.90+.14*swirl.x),.007*swirl.x,vec3(0.),.55,0.);
    }
    var coat=vec3(.020,.020,.021);
    if kind==1 {coat=vec3(.260,.028,.022);}
    if kind==2 {coat=vec3(.026,.082,.052);}
    if kind==3 {coat=vec3(.030,.055,.115);}
    if kind==4 {coat=vec3(.640,.590,.460);}
    let gold=vec3(.560,.390,.150);
    let tall=c.low+c.below;
    var color=coat*(.90+.2*hand.x);
    var shine=0.;
    if c.low<9. {
        for(var k=0;k<2;k++){
            shine=max(shine,covers(c,c.low-select(.06,.74,k==1)*tall,.0011));
        }
    }
    color=mix(color,gold,shine);
    let at=stands(c)+vec2(0.,.10*tall);
    let half=vec2(.30,.24)*tall;
    let in_=min(half.x-abs(at.x),half.y-abs(at.y));
    let print=step(0.,in_)*step(c.low,9.);
    if print>0. {
        var paper=vec3(.700,.640,.500)*(.92+.12*hand.y);
        let mark=max(written(c,any_of(TEAS,c.tone),at-vec2(0.,.35*half.y),.5,.40*half.y,1.6*half.x,.085),max(letters(c,at+vec2(0.,.15*half.y),.17*half.y,1.2*half.x,2.),letters(c,at+vec2(0.,.55*half.y),.14*half.y,1.4*half.x,3.)));
        paper=mix(paper,vec3(.050,.035,.030),.85*mark);
        paper=mix(paper,coat*.8,covers(c,in_-.0020,.0006));
        color=mix(color,paper,print);
    }
    let worn=(1.-smoothstep(.0,.0014,c.edge+.001*(hand.z-.4)))*fine(c,.002);
    color=mix(color,vec3(.42,.41,.39),.6*worn);
    return Finish(color,eased(c,.0012),vec3(0.),mix(.17+.12*hand.x,.55,print),.0);
}
// A gutter or its pipe: a sheet with a white coat. Rain that ran over the edge of a gutter
// left thin grey streaks down it, and what it washed off the roof lies on the bottom.
fn guttering(c:Cut)->Finish{
    let front=f32(c.paint==65)*step(c.low,9.)*(1.-smoothstep(.2,.6,c.up));
    let slow=grains(c.own,.27);
    let run=c.own*vec3(1.,.03,.03);
    let broad=detail(c,run,.040);
    let narrow=detail(c,run,.0065);
    let grit=detail(c,c.own,.0042);
    let dirt=.45*smoothstep(.45,.80,.35*broad.x+.45*narrow.x+.20*slow.x)*front;
    let silt=.85*smoothstep(.60,.90,c.up)*smoothstep(.22,.55,.8*slow.y+.2*grit.y);
    var color=mix(vec3(.700,.695,.670)*(.97+.05*slow.z),vec3(.215,.210,.195),dirt);
    color=mix(color,vec3(.085,.066,.044)*(.5+grit.z),silt);
    color=mix(color,vec3(.560,.565,.570),.9*c.fresh);
    return Finish(color,.0012*silt*grit.y+eased(c,.0012),vec3(0.),mix(.36+.25*dirt,.95,silt),.7*c.fresh*(1.-silt));
}
fn tin(c:Cut)->Finish{
    if c.paint==7 {return dial(c);}
    if c.paint==64 || c.paint==65 {return guttering(c);}
    if c.paint>11 {return barrel(c);}
    if c.paint>7 {return lacquer(c);}
    if c.paint>2 {return bright(c);}
    return enamel(c);
}
fn paper(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.050);
    let hair=detail(c,q*vec3(.3,1.,1.),.0010);
    let k=vec3(fract(c.tone*5.3),fract(c.tone*17.9),fract(c.tone*41.3));
    // A shared return keeps the material switch fast on Chromium/Metal,
    // even for fragments that never select this finish.
    var result:Finish;
    switch c.paint {
        case 1: {
            // A book: two boards in cloth around its pages, and its back at the front.
            let thick=c.half.y;
            let board=select(1.-smoothstep(.0022,.0030,thick-abs(c.q.z)),1.,c.face==2);
            let back=step(.5,f32(c.face==1))*step(0.,c.q.y);
            var cloth=mix(vec3(.150,.040,.035),vec3(.040,.062,.110),step(.22,k.x));
            cloth=mix(cloth,vec3(.050,.085,.058),step(.42,k.x));
            cloth=mix(cloth,vec3(.400,.330,.220),step(.58,k.x));
            cloth=mix(cloth,vec3(.050,.045,.045),step(.74,k.x));
            cloth=mix(cloth,vec3(.330,.140,.055),step(.88,k.x));
            cloth*=.75+.5*k.y;
            let weave=.5+.25*sin(c.own.x*4200.)+.25*sin((c.own.y+c.own.z)*4200.);
            cloth*=1.+.16*(weave-.5)*fine(c,.0016)+.14*(slow.x-.5);
            var ink=0.;
            // On its back the title runs along it. The other thing there is a rule
            // near each end.
            if back>.5 {
                ink=max(written(c,any_of(TITLES,c.tone),c.q.xz*vec2(reads(),1.)-vec2(.02,0.),.5,min(.9*thick,.013),1.1*c.half.x,.08),covers(c,c.half.x-abs(c.q.x)-.016,.0009));
            }
            if c.face==2 {
                let at=c.q.yx*vec2(-reads(),1.)-vec2(0.,.35*c.half.x);
                ink=written(c,any_of(TITLES,c.tone),at,.5,.018,1.4*c.half.y,.07)*step(.45,k.z);
            }
            cloth=mix(cloth,select(vec3(.560,.420,.180),vec3(.700,.660,.560),k.z>.6),.8*ink);
            let rub=(1.-smoothstep(.0,.0020,c.edge+.0016*(slow.y-.5)))*fine(c,.003);
            cloth=mix(cloth,cloth*1.6+.05,.5*rub);
            let leaves=grains(vec3(c.q.z*1.,c.own.x*.01,c.tone*9.),.00042).x;
            let pages=vec3(.660,.590,.450)*(.80+.16*mix(.5,leaves,fine(c,.0012))+.12*slow.z);
            let bound=max(board,back);
            result=Finish(mix(pages*.86,cloth,bound),mix(-.0025,.0001*weave*fine(c,.002),bound),vec3(0.),mix(.92,.72,bound),0.);
        }
        case 2: {
            // A newspaper, folded: its name, a picture, and columns.
            var sheet=vec3(.560,.545,.500)*(.94+.10*slow.x);
            if c.face==2 {
                let at=vec2(-reads()*c.q.y,c.q.x);
                let half=vec2(c.half.y,c.half.x);
                let top=half.y-at.y;
                var ink=.9*written(c,NEWS.x,vec2(at.x,at.y-half.y+.026),.5,.022,1.7*half.x,.08);
                ink=max(ink,covers(c,top-.044,.0005)*step(abs(at.x),.92*half.x));
                ink=max(ink,.75*written(c,NEWS.x+1,vec2(at.x,at.y-half.y+.060),.5,.0125,1.8*half.x,.08));
                ink=max(ink,.65*letters(c,vec2(at.x+.2*half.x,at.y-half.y+.077),.0070,1.35*half.x,3.));
                let wide=1.84*half.x/4.;
                let x=at.x+.92*half.x;
                let column=clamp(floor(x/wide),0.,3.);
                let within=vec2(x-(column+.5)*wide,top-.092);
                let row=floor(within.y/.0036);
                let words=letters(c,vec2(within.x,(row+.5)*.0036-within.y),.0022,.90*wide,10.*column+row+20.);
                let picture=step(.5,column)*step(column,2.5)*step(.0,within.y)*step(within.y,.115);
                let print=words*step(0.,within.y)*step(.012,at.y+half.y)*(1.-picture);
                ink=max(ink,.80*print);
                let scene=.18+.62*smoothstep(.3,.7,grains(vec3(at*vec2(1.,1.6),c.tone*9.),.036).x)*(.6+.4*step(.045,within.y));
                sheet=mix(sheet,vec3(.040),.86*ink);
                sheet=mix(sheet,vec3(.48,.47,.44)*scene,picture);
            }
            sheet*=1.-.30*joint(c,.0012);
            result=Finish(sheet,.0014*grains(q*vec3(1.,.4,1.),.11).x*step(1.5,f32(c.face)),vec3(0.),.94,0.);
        }
        case 3: {
            // A print on a mount, behind glass: hills in the haze, or a plant that
            // somebody drew.
            let at=stands(c);
            let high=dot(abs(c.rise.xy),c.half); let wide=dot(1.-abs(c.rise.xy),c.half);
            let half=vec2(wide,high)-.19*(wide+high);
            let on=at/half;
            let in_=min(half.x-abs(at.x),half.y-abs(at.y));
            var art=vec3(.610,.570,.460)*(.96+.06*slow.x);
            if k.x<.45 {
                art=mix(vec3(.620,.520,.380),vec3(.300,.400,.460),smoothstep(-.2,1.,on.y));
                art=mix(art,vec3(.700,.610,.420),1.-smoothstep(.16,.18,length((at-vec2(k.y-.5,.45)*half)/half.x)));
                for(var i=0;i<4;i++) {
                    let far=f32(i);
                    let ridge=.42-.40*far+.34*(grains(vec3(on.x*.9+far*7.,far,c.tone*31.),.62).x-.5)+.07*grains(vec3(on.x+far*3.,far,c.tone*17.),.11).y;
                    let hill=mix(vec3(.330,.390,.420),vec3(.055,.085,.070),far/3.)*(.9+.2*slow.y);
                    art=mix(art,hill,smoothstep(.0,.012,ridge-on.y));
                }
            } else {
                // A stem with leaves in pairs, smaller and smaller.
                let bend=.10*sin(on.y*1.7+k.y*6.);
                let x=on.x-bend;
                var ink=step(abs(x),.012)*step(-.88,on.y)*step(on.y,.74);
                let i=floor((on.y+.62)/.21);
                let up=(on.y+.62)-i*.21;
                let long=.62-.075*i;
                let to=vec2(abs(x),up-.10-.42*abs(x));
                let t=to.x/max(long,.05);
                let broad=.19*long*sqrt(max(t*(1.-t),0.))*2.;
                let blade=step(0.,i)*step(i,6.)*step(abs(to.y),broad);
                let vein=step(abs(to.y),.006)+step(abs(fract(t*9.+abs(to.y)*6.)-.5),.06);
                let green=mix(vec3(.140,.215,.120),vec3(.250,.290,.130),k.z)*(.75+.5*slow.y);
                art=mix(art,green*mix(1.,.62,min(vein,1.)*fine(c,.004)),blade);
                art=mix(art,green*.6,ink);
            }
            var sheet=mix(vec3(.700,.685,.640),art,step(0.,in_));
            sheet*=1.-.35*(1.-smoothstep(.0,.0016,abs(in_)))*fine(c,.002);
            sheet*=1.-.40*(1.-smoothstep(.0,.010,c.edge));
            result=Finish(sheet,0.,vec3(0.),.05,0.);
        }
        case 4: {
            // A black board: what somebody wrote with chalk, and what they wiped off.
            let at=stands(c);
            let high=dot(abs(c.rise.xy),c.half); let wide=dot(1.-abs(c.rise.xy),c.half);
            let smudge=grains(vec3(at*vec2(.5,1.),c.tone*9.),.16);
            // The hand leans, and is not quite steady.
            let hand=at-vec2(.12*at.y,0.)+.10*high*(grains(vec3(at,c.tone*9.),.055).xy-.5);
            var ink=.95*written(c,BOARD.x,hand-vec2(0.,.62*high),.5,.22*high,1.3*wide,.065);
            for(var i=0;i<5;i++) {
                let y=.22-.24*f32(i);
                ink=max(ink,.85*written(c,MENU.x+i,hand-vec2(-.80*wide,y*high),0.,.13*high,1.1*wide,.075));
                ink=max(ink,.85*written(c,PRICES.x+i,hand-vec2(.82*wide,y*high),1.,.13*high,.4*wide,.075));
            }
            ink=max(ink,covers(c,at.y-.40*high,.0022)*step(abs(at.x),.62*wide));
            let dust=mix(.6,smoothstep(.25,.6,hair.x),fine(c,.0016));
            let board=vec3(.026,.030,.029)+.045*smoothstep(.35,.8,smudge.x)*(.6+.4*smudge.y);
            result=Finish(mix(board,vec3(.700,.690,.650),ink*dust),0.,vec3(0.),.88,0.);
        }
        case 5: {
            // Yellow, or white, with a few lines by hand.
            let at=stands(c);
            let high=dot(abs(c.rise.xy),c.half); let wide=dot(1.-abs(c.rise.xy),c.half);
            var ink=0.;
            for(var i=0;i<4;i++) {ink=max(ink,written(c,ERRANDS.x+i,at-vec2(-.72*wide,(.55-.34*f32(i))*high),0.,.20*high,1.5*wide,.07));}
            let sheet=select(vec3(.720,.710,.670),vec3(.720,.590,.160),k.x<.5)*(.95+.08*slow.x);
            result=Finish(mix(sheet,vec3(.060,.070,.160),.7*ink),0.,vec3(0.),.85,0.);
        }
        case 0: {
            // Kraft paper, creased by whoever carried it.
            let crease=strewn(q,.055);
            let bent=(roll(floor(crease.yzw*97.))-.5)*.34;
            let fibre=.90+.20*hair.x;
            var bag=vec3(.420,.290,.165)*fibre*(.86+.22*slow.x);
            bag*=1.-.35*(1.-smoothstep(.0,.004,c.edge));
            result=Finish(bag,.0015*slow.y,select(vec3(0.),bent,c.fresh<.1),.90,0.);
        }
        default: {
            // A carton in the colour of its tea, with a label on both wide sides.
            var card=vec3(.032,.031,.033);
            switch c.paint-8 {
                case 1: {card=vec3(.300,.036,.028);}
                case 2: {card=vec3(.045,.110,.075);}
                case 3: {card=vec3(.640,.600,.500);}
                case 4: {card=vec3(.500,.285,.070);}
                default: {}
            }
            card*=.92+.12*slow.x;
            let at=stands(c);
            if c.face==2 {
                let high=dot(abs(c.rise.xy),c.half); let wide=dot(1.-abs(c.rise.xy),c.half);
                let in_=min(.72*wide-abs(at.x),.50*high-abs(at.y));
                if in_>0. {
                    var label=vec3(.690,.640,.520);
                    let ink=max(written(c,any_of(TEAS,c.tone),at-vec2(0.,.20*high),.5,.22*high,1.3*wide,.085),max(letters(c,at+vec2(0.,.06*high),.08*high,1.*wide,2.),letters(c,at+vec2(0.,.24*high),.08*high,1.1*wide,3.)));
                    label=mix(label,vec3(.060,.045,.040),.85*ink);
                    card=mix(label,vec3(.420,.290,.110),covers(c,in_-.0022,.0008));
                }
            }
            let rub=(1.-smoothstep(.0,.0016,c.edge+.0010*(slow.y-.5)))*fine(c,.002);
            card=mix(card,vec3(.600,.540,.440),.45*rub);
            result=Finish(card,eased(c,.0016),vec3(0.),.58,0.);
        }
    }
    return result;
}
// Dry tea, whatever it is in.
fn tea(in_:Cut)->Cut{
    var c=in_;
    c.paint=4;
    return c;
}
fn food(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.030);
    let spot=detail(c,q,.0060);
    let grit=detail(c,q,.0016);
    let up=dot(c.q,c.rise);
    let k=fract(c.tone*17.3);
    let flesh=c.fresh;
    var result:Finish;
    switch c.paint {
        case 1: {
            // Red on the side that saw the sun, with fine streaks from end to end.
            let around=stands(c).x;
            let streak=grains(vec3(around,up*.10,c.tone*31.),.0032);
            let sun=smoothstep(.25,.70,.55*slow.x+.45*k+.22*(streak.x-.5));
            var skin=mix(vec3(.480,.420,.080),vec3(.400,.030,.022),sun);
            skin=mix(skin,vec3(.560,.460,.170),.55*smoothstep(.78,.92,spot.x)*fine(c,.003));
            skin=mix(skin,vec3(.080,.055,.025),smoothstep(.010,.004,c.below));
            result=Finish(mix(skin,vec3(.760,.700,.480),flesh),.0006*slow.y,vec3(0.),mix(.22,.7,flesh),0.);
        }
        case 2,3: {
            var peel=select(vec3(.760,.590,.070),vec3(.740,.270,.022),c.paint==2);
            let pore=strewn(q,.0026);
            peel*=.88+.20*slow.x;
            peel*=1.-.25*(1.-smoothstep(.0,.0009,pore.x))*fine(c,.002);
            result=Finish(mix(peel,vec3(.780,.560,.200),flesh),-.00035*(1.-smoothstep(.0,.0010,pore.x))*fine(c,.002),vec3(0.),mix(.36,.6,flesh),0.);
        }
        case 4: {
            // Dry tea: black, green, red or with flowers in it.
            let leaf=strewn(q,.0070);
            var dark=vec3(.030,.020,.013); var pale=vec3(.120,.075,.038);
            if k>.35 {dark=vec3(.045,.052,.022); pale=vec3(.190,.200,.095);}
            if k>.60 {dark=vec3(.110,.030,.012); pale=vec3(.330,.115,.045);}
            if k>.82 {dark=vec3(.085,.070,.030); pale=vec3(.560,.430,.150);}
            let color=mix(dark,pale,leaf.y*leaf.z);
            result=Finish(color,.002*leaf.y*fine(c,.006),vec3(0.),.9,0.);
        }
        case 5: {
            // Pasta, broken short: rods that lie all ways.
            let rod=strewn(q*vec3(1.,1.,.45),.0095);
            let color=mix(vec3(.720,.510,.190),vec3(.300,.170,.045),smoothstep(.0025,.0060,rod.x))*(.8+.3*rod.y);
            result=Finish(color,-.0030*smoothstep(.0,.0060,rod.x)*fine(c,.008),vec3(0.),.55,0.);
        }
        case 6: {result=Finish(vec3(.760,.735,.680)*(.94+.08*slow.x),.0006*spot.x,vec3(0.),.95,0.);}
        case 7: {
            let bean=strewn(q,.0052);
            let color=mix(vec3(.560,.215,.070)*(.75+.5*bean.y),vec3(.160,.050,.018),smoothstep(.0012,.0034,bean.x));
            result=Finish(color,-.0018*smoothstep(.0,.0034,bean.x)*fine(c,.005),vec3(0.),.70,0.);
        }
        default: {
            // Bread. It tore open along two cuts, and has flour on its crust.
            let along=c.q.x;
            let cut=abs(fract(along/.075+.5+.8*c.q.y)-.5)*.075;
            let torn=(1.-smoothstep(.006,.014,cut+.004*(slow.y-.5)))*smoothstep(.0,.03,up+.01);
            var crust=mix(vec3(.270,.150,.075),vec3(.470,.310,.170),smoothstep(.3,.8,slow.x+.3*(spot.x-.5)));
            crust=mix(crust,vec3(.690,.540,.340)*(.85+.3*spot.y),torn);
            crust=mix(crust,vec3(.780,.740,.660),.50*smoothstep(.50,.80,.6*slow.z+.4*spot.z)*smoothstep(-.02,.03,up)*(1.-torn));
            let crumb=pocks(c,q,.010,.8);
            result=Finish(mix(crust*(.86+.28*grit.x),vec3(.760,.660,.480),flesh),.0016*spot.y-.004*torn-crumb*flesh,vec3(0.),.86,0.);
        }
    }
    return result;
}
// What grows in a pot: stiff blades with bands, small leaves, and tulips.
fn leaf(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.040);
    let k=vec2(fract(c.tone*17.3),fract(c.tone*41.3));
    let up=dot(c.q,c.rise);
    if c.paint==2 {
        // A stem leans, so its height is that on itself.
        let high=.5+.5*up/max(c.below+up,.001);
        let vein=grains(vec3(stands(c).x,up*.08,c.tone*9.),.0030);
        var petal=mix(vec3(.620,.110,.060),vec3(.700,.520,.130),step(.55,k.x));
        petal=mix(petal,vec3(.660,.570,.500),step(.82,k.x));
        petal*=.78+.30*vein.x+.10*slow.x;
        petal=mix(vec3(.300,.340,.110),petal,smoothstep(.80,.86,high));
        let stem=vec3(.115,.205,.060)*(.8+.3*slow.x);
        return Finish(mix(stem,petal,smoothstep(.785,.80,high)),0.,vec3(0.),.52,0.);
    }
    let across=c.q.y/max(c.half.y,.001);
    if c.paint==1 {
        let rib=1.-smoothstep(.0,.10,abs(across));
        let vein=1.-smoothstep(.06,.30,abs(fract((c.q.x-.6*abs(c.q.y))/.0085)-.5));
        let green=mix(vec3(.070,.165,.034),vec3(.150,.270,.062),k.x)*(.84+.24*slow.x);
        return Finish(mix(green,green*1.5+.01,.45*max(rib,.6*vein*fine(c,.004))),-.0006*vein*fine(c,.004),vec3(0.),.46,0.);
    }
    let band=smoothstep(.40,.62,grains(vec3(c.q.x+.10*c.q.y*(slow.y-.5),c.q.y*.18,c.tone*13.),.017).x);
    var green=mix(vec3(.032,.078,.036),vec3(.150,.215,.120),.75*band)*(.86+.22*slow.x);
    green=mix(green,vec3(.420,.400,.130),step(.45,k.y)*smoothstep(.0055,.0040,c.edge));
    return Finish(green,.0006*band,vec3(0.),.38,0.);
}
// The mouth of a cup, a bowl or a pot is a flat face. What shows there is where
// the eye meets the inside behind it: that place, how it leans, and how much
// light gets down to it. A narrow one has a straight wall, a wide one is round. From above
// it may be longer one way, as a tub is.
fn look_into(c:ptr<function,Cut>)->vec4<f32>{
    let mouth=(*c).half; let rim=min(mouth.x,mouth.y);
    let on=(*c).on; let eye=(*c).eye;
    (*c).half=vec2(50.);
    (*c).edge=rim*(1.-length(on/mouth));
    let wide=mouth-max(.0040,.075*rim);
    if length(on/wide)>1. || (*c).fresh>.01 || eye.z<.01 {return vec4(0.,0.,0.,1.);}
    let high=2.*abs((*c).q[(*c).face]);
    let deep=.88*high;
    let share=dot(on/wide,on/wide)-1.;
    let turn=dot(on/wide,-eye.xy/wide);
    let flat_=dot(eye.xy/wide,eye.xy/wide);
    let full=((*c).paint&24)!=0;
    var far:f32; var n:vec3<f32>; var light:f32;
    if high>1.1*rim {
        far=(sqrt(max(turn*turn-flat_*share,0.))-turn)/max(flat_,1.e-6);
        // Tea, or soil, is close below its rim.
        let foot=select(deep,.14*high,full)/eye.z;
        n=select(vec3((eye.xy*far-on)*min(wide.x,wide.y)/(wide*wide),.05),vec3(0.,0.,1.),foot<far);
        if foot<far && full {(*c).face=4;}
        far=min(far,foot);
        light=.95*exp(-.75*far*eye.z/min(wide.x,wide.y));
    } else {
        let b=eye.z+2.*deep*turn;
        far=-2.*deep*share/(b+sqrt(max(b*b-4.*deep*deep*flat_*share,0.)));
        n=vec3((eye.xy*far-on)*2.*deep/(wide*wide),1.);
        light=1.-.45*far*eye.z/deep;
        // Coals reach almost to the rim.
        let foot=.05*high/eye.z;
        if full && foot<far {
            far=foot;
            n=vec3(0.,0.,1.);
            light=1.;
            (*c).face=4;
        }
    }
    (*c).own+=vec3(-eye.xy*far,eye.z*far);
    (*c).edge=50.;
    let leans=frame*normalize(n)-frame[2];
    return vec4((vec4(leans,0.)*u.view).xyz,light);
}

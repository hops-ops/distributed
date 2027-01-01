// Bricks that were thrown into a mould by hand and fired in a clamp, and
// concrete. Half of each joint belongs to the brick on either side. An odd paint
// is one that lay close to the fire. Half of it, up to 3, is how much black rain
// ran over it. 8 more is the red clay that villages burnt. From 16 on they came out of a
// factory, in five colours, and were laid with care in grey mortar.
fn fired(kind:i32,r:vec4<f32>)->vec3<f32>{
    switch kind {
        case 1: {
            let warm=mix(vec3(.300,.135,.082),vec3(.165,.080,.056),r.y);
            return mix(mix(warm,vec3(.360,.225,.140),.85*step(.80,r.z)),vec3(.070,.050,.044),.85*step(.78,r.w));
        }
        case 2: {return mix(mix(vec3(.365,.128,.086),vec3(.255,.086,.062),r.y),vec3(.145,.062,.050),.75*step(.88,r.w));}
        case 3: {return mix(mix(vec3(.150,.130,.122),vec3(.092,.080,.078),r.y),vec3(.205,.145,.112),.65*step(.80,r.w));}
        case 4: {return mix(mix(vec3(.545,.430,.290),vec3(.450,.335,.215),r.y),vec3(.330,.220,.140),.55*step(.86,r.w));}
        default: {return mix(vec3(.700,.685,.640),vec3(.665,.648,.602),r.y);}
    }
}
fn brick(c:Cut)->Finish{
    let q=c.own;
    let old=1.-c.fresh;
    let kind=c.paint>>4;
    let made=select(0.,1.,kind>0);
    let coat=select(0.,1.,kind>4);
    let r=fract(c.tone*vec4(5.3,9.7,13.1,29.3));
    let wall=grains(c.place,1.3);
    let lump=grains(q,.040);
    let dent=detail(c,q.yzx,.0105);
    let grit=detail(c,q.zxy,.0038);
    let sand=detail(c,q.yxz,.0014);
    // Its edges wore off, more on soft ones, and here and there one broke.
    let chip=mix(.009,.004,made)*smoothstep(.66,.86,detail(c,q.zyx,.021).x)*r.z;
    let ragged=(1.-.66*made)*(.0060*(lump.x-.5)+.0024*(dent.x-.5)+.0016*(grit.x-.5));
    let joint=mortar(c,.0050+ragged+chip,mix(mix(.0012,.0070,wall.x*wall.x*1.6),.0045,made),mix(mix(.004,.012,r.x),.0035,made));

    // From orange over red to brown, as the kiln had it.
    var color=mix(vec3(.372,.250,.192),vec3(.300,.198,.162),r.y);
    color=mix(color,vec3(.430,.290,.190),.8*step(.90,r.z));
    color=mix(color,vec3(.215,.145,.125),.8*step(.86,r.w));
    color*=mix(.78,1.20,r.x);
    if (c.paint&8)!=0 {color*=vec3(1.30,1.06,.92);}
    if kind>0 {color=fired(kind,r)*(1.+mix(.28,.07,coat)*(r.x-.5));}
    // One end lay closer to the fire.
    let scorch=smoothstep(.35,1.1,r.w*c.on.x/max(c.half.x,.01)+.8*(lump.y-.3));
    color=mix(color,vec3(.150,.115,.105),mix(.45,.14,made)*(1.-coat)*scorch);
    // Folds where the clay did not fill the mould, and pits where a straw burnt.
    let fold=detail(c,vec3(q.x*.22,q.y,q.z)+.010*(lump-.5),.0095);
    let crease=smoothstep(.62,.84,fold.x)*smoothstep(.52,.80,lump.z+.40*(r.y-.5));
    let pit=pocks(c,q,.017,.35+.6*r.z);
    color*=mix((.76+.48*lump.y)*(.90+.20*dent.y),.94+.12*lump.y,made);
    color*=1.+mix(1.,.55-.35*coat,made)*(.62*(sand.x-.5)+.50*(grit.y-.5)+.36*(dent.z-.5));
    // Grains of the sand that kept it from sticking to the mould.
    color=mix(color,vec3(.500,.400,.300),mix(.38,.10*(1.-coat),made)*smoothstep(.60,.80,sand.z*.6+grit.z*.4));
    color*=1.-.38*(1.-.7*made)*crease;
    color*=1.-min(.5,170.*pit)*(1.-.5*made);
    var relief=(1.-.5*made)*(.0040*lump.x+.0019*dent.z+.0012*grit.y+.0005*sand.x-.0024*crease-pit);
    var rough=.93;
    if (c.paint&1)==1 {
        // Ash melted on it and ran, and cracked when it cooled.
        let glass=smoothstep(.25,.55,r.z+.5*(lump.x-.5));
        let ash=mix(vec3(.095,.104,.112),mix(vec3(.300,.310,.300),vec3(.420,.390,.320),r.x),smoothstep(.28,.72,.35*dent.x+.35*lump.z+.3*grit.x));
        color=mix(color,ash*(.65+.7*sand.x),.88*glass);
        rough=mix(rough,.52,glass);
    }

    // Lime with sharp sand. More of it stuck to the bricks than was needed.
    var lime=mix(vec3(.480,.435,.355),vec3(.680,.625,.520),.5*wall.y+.5*lump.z);
    lime=mix(lime,mix(vec3(.390,.372,.340),vec3(.500,.480,.440),.5*wall.y+.5*lump.z),made);
    lime=mix(lime,color*.94,coat);
    lime*=1.+.60*(grit.x-.5)+.60*(sand.y-.5);
    let smear=(1.-joint.fill)*(1.-smoothstep(.0,.005,joint.edge+.016*(dent.x-.30)+.010*(lump.x-.5)))*fine(c,.006);
    color=mix(color,lime,max(joint.fill,mix(.65,.22,made)*smear)*old);
    relief=relief*(1.-joint.fill)+joint.relief*old+(.0007*grit.x+.0005*sand.y)*joint.fill;

    // Salt that came out white, soot, and lichen.
    color=mix(color,vec3(.560,.535,.490),mix(.42,.10,made)*smoothstep(.50,.80,wall.z*.7+.3*lump.x)*(.4+.6*grit.z)*old*(1.-c.inside));
    color*=(1.-mix(.55,.16,made)*soot(c)*(.6+.4*dent.y)*old)*mix(.84+.32*smoothstep(.25,.75,grains(c.place,3.1).x),1.,.6*made);
    // Under a sill or at the foot of a wall more ran down, in streaks.
    let ran=grains(vec3(c.place.x+c.place.z,.10*c.high,0.),.085);
    let black=f32((c.paint/2)&3)/3.*smoothstep(.30,.68,.60*ran.x+.40*wall.x);
    color*=1.-.58*black*old*(1.-c.inside);
    let grown=lichen(c,q,.55*(1.-made)*smoothstep(.50,.75,.7*wall.y+.3*r.y+.2*c.up));
    color=mix(color,grown.rgb,grown.a);

    // Inside it is raw and red, and full of grit.
    let crumb=mix(vec3(.440,.245,.170),vec3(.530,.335,.235),dent.x)*(.62+.45*sand.x+.35*grit.x);
    var core=mix(crumb,vec3(.590,.500,.400),.55*smoothstep(.66,.80,grit.y));
    if kind>0 && kind!=2 && kind<5 {core=mix(core,1.25*fired(kind,vec4(.5)),.75);}
    var tilt=(r.xyz-.5)*mix(.07,.03,made)*old;
    if c.fresh>0. {
        let scar=scars(c,q+.012*(lump-.5),.034);
        color=mix(color,core*(.76+.24*scar.ridge+.24*scar.tone),.92*c.fresh);
        relief=mix(relief,scar.relief+.0014*dent.x+.0008*grit.x+.0003*sand.x,c.fresh);
        tilt=mix(tilt,.55*scar.tilt,c.fresh);
    }
    return Finish(color,relief,tilt,rough,0.);
}
// One of many pieces on a face: a place from its middle, half of its size, and
// what only it is called.
fn single(c:Cut,at:vec2<f32>,half:vec2<f32>,name:vec3<f32>)->Cut{
    var o=c;
    let r=roll(name+vec3(0.,0.,16.*floor(c.tone*61.)));
    o.q=vec3(at,0.);
    o.own=vec3(at,0.)+r*vec3(17.3,13.1,11.7);
    o.on=at;
    o.half=half;
    o.edge=min(half.x-abs(at.x),half.y-abs(at.y));
    o.low=half.y+at.y;
    o.tone=r.y;
    return o;
}
// The same place on a face whose longer side runs that way.
fn turned(c:Cut,way:vec2<f32>)->Cut{
    var o=c;
    let x=frame[0]; let y=frame[1];
    frame=mat3x3(way.x*x+way.y*y,way.x*y-way.y*x,frame[2]);
    o.eye=vec3(dot(c.eye.xy,way),way.x*c.eye.y-way.y*c.eye.x,c.eye.z);
    o.on=vec2(dot(c.on,way),way.x*c.on.y-way.y*c.on.x);
    o.half=select(c.half.yx,c.half,abs(way.x)>.5);
    return o;
}
// A row that begins at 0 and ends at `end`, cut about every `long`, not everywhere
// alike, and in every other row between those: the middle and half of the part
// around `x`, and its number.
fn part(x:f32,end:f32,long:f32,row:f32,loose:f32)->vec3<f32>{
    let count=max(round(end/long),1.);
    if count<2. {return vec3(.5*end,.5*end,0.);}
    let step_=end/count;
    let shift=select(0.,.5,fract(.5*row)>.25);
    let t=x/step_+shift;
    let i=floor(t);
    var lo=cutting(i,row,loose); var hi=cutting(i+1.,row,loose);
    var n=i;
    if t<lo {hi=lo; n=i-1.; lo=cutting(n,row,loose);}
    else if t>=hi {lo=hi; n=i+1.; hi=cutting(n+1.,row,loose);}
    lo=select(max((lo-shift)*step_,0.),0.,n<=0.);
    hi=select((hi-shift)*step_,end,n+1.>=count+shift);
    return vec3(.5*(lo+hi),.5*(hi-lo),n);
}
fn cutting(i:f32,row:f32,loose:f32)->f32{
    return i+loose*(roll(vec3(i,row,5.)).x-.5);
}
// The side of a wall that was laid to be plastered: a row of long sides, one of
// ends, and on them the lime that stayed when the plaster came off.
fn backing(surface:Cut)->Finish{
    const ROW_:f32=.082;
    var c=surface;
    if select(c.rise.x,c.rise.y,c.face==0)>.5 {c=turned(c,vec2(0.,-1.));}
    let slow=grains(c.place,.42);
    let film=smoothstep(.50,.74,.52*slow.x+.30*detail(c,c.place.yzx,.045).x+.24*detail(c,c.place,.011).y);
    let lime=vec3(.560,.525,.455)*(.82+.30*slow.y);
    let share=1.-smoothstep(.40,.95,c.pixel/ROW_);
    var look=Finish(vec3(.330,.240,.190)*(.80+.40*slow.z),0.,vec3(0.),.93,0.);
    if share>0. {
        let place=c.on+c.half;
        let size=2.*c.half;
        let high=size.y/max(round(size.y/ROW_),1.);
        let row=floor(place.y/high);
        let up=place.y-(row+.5)*high;
        // Beside each other they agree on which rows are which.
        let ends=fract(.5*floor((c.level-up)/ROW_))>.25;
        let x=part(place.x,size.x,select(.244,.122,ends),row,.08);
        var one=single(c,vec2(place.x-x.x,up),vec2(x.y,.5*high),vec3(x.z,row,1.));
        one.bare=vec2(0.);
        one.paint=0;
        let far=look.color;
        look=brick(one);
        look.color=mix(far,look.color,share);
    }
    look.color=mix(look.color,lime,.62*film*(1.-c.fresh));
    return look;
}
// What old walls have inside: broken bricks, more or less in courses, in more
// lime than the front would show.
fn rubble_core(c:Cut)->Finish{
    let q=c.own;
    let lump=grains(q,.045);
    let dent=detail(c,q.yzx,.014);
    let grit=detail(c,q.zxy,.0042);
    // On a level face one sees their wide sides, on any other one the courses.
    let lies=c.low>49.;
    let level=select(select(q.xy,q.xz,c.rise.y>.5),q.yz,c.rise.x>.5);
    let at=select(vec2(dot(q,1.-c.rise),c.high),level,lies)+.016*(lump.yx-.5)+.006*(dent.yx-.5);
    let thick=select(.075,.112,lies);
    let row=at.y/thick;
    let r=roll(vec3(floor(row),floor(c.tone*97.),5.));
    let along=at.x/mix(.105,.190,r.x)+7.*r.y;
    let own=roll(vec3(floor(along),floor(row),floor(c.tone*89.)));
    // No two are as long, and lime is all there is where one is missing.
    let across=(.5-abs(fract(along)-.5))*.13-.012*own.x;
    let bed=(.5-abs(fract(row)-.5))*thick-.006*own.y;
    let edge=min(across,bed)-.05*step(.88,own.z);
    let bare=smoothstep(.002,.008,edge-.012*smoothstep(.50,.80,lump.z));
    let lime=vec3(.500,.455,.370)*(.72+.34*lump.y+.18*dent.z+.30*grit.x);
    var clay=mix(vec3(.350,.215,.160),vec3(.245,.150,.120),own.x);
    clay=mix(clay,vec3(.400,.270,.180),step(.75,own.y))*(.62+.40*dent.y+.40*grit.y);
    // Lime sticks to them, and a shadow lies where they stand back.
    clay=mix(clay,lime,.55*smoothstep(.52,.74,.6*dent.x+.4*lump.y));
    let color=mix(lime*(1.-.40*smoothstep(-.006,.002,edge)),clay,bare);
    let relief=.010*bare*(.4+own.z)+.007*lump.x+.004*dent.x+.0012*grit.x;
    return Finish(color,relief,(own-.5)*.22*bare,.95,0.);
}
fn concrete(c:Cut)->Finish{
    if c.paint==1 {
        if c.face<3 && c.low<49. {return backing(c);}
        return rubble_core(c);
    }
    if c.paint==2 {return cinder(c);}
    let q=c.own;
    let old=1.-c.fresh;
    let lump=grains(q,.12);
    let dent=grains(q.yzx,.016);
    let sand=grains(q.zxy,.0020);
    var color=mix(vec3(.330,.322,.300),vec3(.455,.445,.415),.6*lump.x+.4*c.tone);
    // Each board of the form left its own grey, its grain, and a fin of cement
    // where the next one began.
    let board=c.high/.125+3.*c.tone;
    let plank=roll(vec3(floor(board),floor(c.tone*91.),3.));
    let gap=min(fract(board),1.-fract(board))*.125;
    let grain=grains(vec3(q.x*.05,q.y*.05,0.)+vec3(0.,0.,c.high),.004);
    color*=.88+.24*plank.x+.12*(grain.x-.5)*fine(c,.006);
    let fin=covers(c,gap,.0018)*old*step(.4,plank.y);
    color*=1.-.22*fin;
    // Bubbles rose along the form.
    let hole=pocks(c,q,.040,.8)*old;
    color*=1.+.22*(sand.x-.5)*fine(c,.003)+.20*(dent.x-.5)*fine(c,.02);
    color*=1.-min(.55,200.*hole);
    // Water ran down it: it left dirt, lime, and rust from the iron inside.
    let run=grains(c.place*vec3(1.,.07,1.),.060);
    let far=grains(c.place*vec3(1.,.5,1.),1.1);
    color*=1.-.44*smoothstep(.42,.74,.5*run.x+.5*far.x)*(.6+.4*dent.y)*old;
    color=mix(color,vec3(.560,.545,.505),.40*smoothstep(.54,.76,.5*run.y+.5*far.y)*old);
    color=mix(color,color*vec3(1.02,.76,.52),.70*smoothstep(.60,.78,.5*run.z+.5*far.z)*old);
    let seam=joint(c,.0025)*old;
    color*=1.-.55*seam;
    var relief=.0014*lump.y+.0007*dent.y*fine(c,.02)+.0004*grain.x*fine(c,.006)+.0002*sand.x*fine(c,.003)+.0013*fin*fine(c,.003)-hole-.004*seam;
    // Gravel shows where it broke.
    if c.fresh>0. {
        let stone=strewn(q,.021);
        let pebble=1.-smoothstep(.0085,.0105,stone.x+.002*(dent.x-.5));
        let core=mix(vec3(.420,.405,.370)*(.8+.4*sand.x),mix(vec3(.210,.200,.190),vec3(.460,.400,.330),stone.y),pebble);
        color=mix(color,core,.92*c.fresh);
        relief+=c.fresh*(.006*lump.x+.005*pebble+.001*sand.x);
    }
    return Finish(color,relief,vec3(0.),.92,0.);
}

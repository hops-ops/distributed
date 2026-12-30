// Weathered bedrock for cliffs, outcrops and boulders. `q` is in metres. The
// pattern repeats every 40 m, so it runs on from one room into the next.
struct Stone {
    color:vec3<f32>,
    relief:f32, // metres in front of the drawn face
    tilt:vec3<f32>, // of the broken faces, in the room's frame
    grit:vec3<f32>, // how fast the grit on them rises, each way
    rough:f32,
}
fn stone_cell(i:vec3<f32>,wrap:f32)->vec3<f32>{
    let q=vec3(i.x-wrap*floor(i.x/wrap),i.y,i.z-wrap*floor(i.z/wrap));
    var a=fract(q*vec3(.1031,.1030,.0973)+vec3(.31,.17,.71));
    a+=dot(a,a.yxz+33.33);
    return fract((a.xxy+a.yxx)*a.zyx);
}
// Smooth noise, `n` cells to 40 m, and after it how fast it rises to a metre each way.
// Only x and z repeat: for another pattern move `q` up, and never swap y with one of them.
fn stone_waves(q:vec3<f32>,n:f32)->vec4<f32>{
    let p=q*n*.025;
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    let at=vec2(0.,1.);
    // Four edges along x, by z and then y: where they start and end.
    let start=vec4(stone_cell(i,n).x,stone_cell(i+at.xxy,n).x,stone_cell(i+at.xyx,n).x,stone_cell(i+at.xyy,n).x);
    let end=vec4(stone_cell(i+at.yxx,n).x,stone_cell(i+at.yxy,n).x,stone_cell(i+at.yyx,n).x,stone_cell(i+at.yyy,n).x);
    let edges=mix(start,end,h.x);
    let sides=mix(edges.xz,edges.yw,h.z);
    let rise=mix(end.xz-start.xz,end.yw-start.yw,h.z);
    let slope=vec3(mix(rise.x,rise.y,h.y),sides.y-sides.x,mix(edges.y-edges.x,edges.w-edges.z,h.y));
    return vec4(mix(sides.x,sides.y,h.y),slope*6.*f*(1.-f)*n*.025);
}
fn stone_noise(q:vec3<f32>,n:f32)->f32{return stone_waves(q,n).x;}
// How high rain stands over flat ground, in metres: it runs together where that has
// settled, and off a slope. `up` is the vertical part of the way out of the ground.
fn standing(p:vec2<f32>,up:f32,wet:f32)->f32{
    let lie=.7*stone_noise(vec3(p.x,17.,p.y),18.)+.3*stone_noise(vec3(p.x,29.,p.y),50.);
    return .30*(lie-.5)+.010-.12*(1.-clamp(wet,0.,1.))-9.*(1.-up);
}
// How far off a face has pixels as large as here, if one looks straight at it.
fn stone_away(q:vec3<f32>)->f32{return sqrt(length(cross(dpdx(q),dpdy(q))))/.0013;}
// Skewed to all faces of a room, or the cells of the finest noise show as squares on them.
const SKEWED=mat3x3<f32>(0.,.8,.6,-.8,.36,-.48,-.6,-.48,.64);
// Grit from 12 cm down to half a centimetre around zero, and its slope. Each size leaves before it is
// finer than the pixels.
fn stone_grit(q:vec3<f32>,away:f32)->vec4<f32>{
    var sum=vec4(0.);
    let sizes=array(vec3(320.,.42,24.),vec3(960.,.34,9.),vec3(2560.,.30,3.6),vec3(8000.,.26,1.3));
    for(var k=0;k<4;k++){
        let size=sizes[k];
        let share=size.y*(1.-smoothstep(size.z*vec2(1.,.55),size.z*vec2(2.2,1.35),vec2(away)));
        if share.x<=0. {break;}
        let grain=stone_waves(SKEWED*q+f32(k)*1.7,size.x);
        sum+=share.xyyy*vec4(2.*grain.x-1.,2.*grain.yzw*SKEWED);
    }
    return sum;
}
// Broken blocks: distance to the nearest edge and three random numbers of
// the block, which the face it shows is tilted by.
fn stone_blocks(q:vec3<f32>,n:f32)->vec4<f32>{
    let p=q*n*.025;
    let base=floor(p-.5);
    var near=vec2(9.);
    var block=vec3(0.);
    for(var k=0;k<8;k++){
        let i=base+vec3(f32(k&1),f32((k>>1)&1),f32(k>>2));
        let r=stone_cell(i,n);
        let d=p-i-.5-.8*(r-.5);
        let far=length(d);
        if far<near.x {near=vec2(far,near.x); block=r;}
        else if far<near.y {near.y=far;}
    }
    return vec4(near.y-near.x,block);
}
// Shoots of moss from above, each a star of seven narrow leaves: how the topmost leans
// at a place in metres, and how bright it is, .5 on average.
fn moss_shoots(p:vec2<f32>)->vec3<f32>{
    var top=vec3(0.,0.,.10);
    var highest=-1.;
    for(var k=0;k<8;k++){
        let layer=f32(k>>2u);
        let q=p*(76.+37.*layer)+5.3*layer;
        let cell=floor(q-.5)+vec2(f32(k&1),f32((k>>1u)&1));
        let r=stone_cell(vec3(cell.x,51.+layer,cell.y),4096.);
        if r.z<highest {continue;}
        let d=q-cell-.5-.6*(r.xy-.5);
        let out=length(d);
        let leaf=abs(cos(3.5*(atan2(d.y,d.x)+6.2832*r.x)));
        if out>.26+.62*leaf*leaf {continue;}
        highest=r.z;
        top=vec3(d*1.5,(.22+.62*r.z)*(.62+.50*leaf)*(.72+.75*out));
    }
    return top;
}
// The kinds of rock, by the pair of numbers that a vertex carries.
const GRANITE=0;
const SANDSTONE=1;
const SLATE=2;
const BASALT=3;
fn rock_kind(code:vec2<f32>)->i32{return i32(code.x>.5)+2*i32(code.y>.5);}
// The middle of the column at a place, laid out as in upland.rs.
fn basalt_column(p:vec2<f32>)->vec2<f32>{
    let row=floor(p.y);
    let shift=.5*(row-2.*floor(row*.5));
    let a=vec2((floor(p.x*.8-shift+.5)+shift)*1.25,row);
    let b=vec2((floor(p.x*.8+shift)+.5-shift)*1.25,row+1.);
    return select(b,a,dot(p-a,p-a)<=dot(p-b,p-b));
}
// Slate splits into sheets, which lean the way the simulation's fins do.
fn slate_sheet(q:vec3<f32>)->f32{return .35*q.x+.175*q.z+.45*q.y;}
// Flat sheets broken off one behind the other, about 1.7/n metres thick, each of which
// ends somewhere: how far it stands out here, and how much of the gap below it is seen.
fn cleaved(q:vec3<f32>,n:f32,ends:f32)->vec2<f32>{
    let at=slate_sheet(q)*n;
    // Some are thrice as thick as others.
    let sheet=at+.9*sin(at*.8975979)+.35*stone_noise(q,ends);
    let much=stone_cell(vec3(floor(sheet),11.,n),7.*n).x;
    let broken=smoothstep(.42,.58,stone_noise(q+vec3(3.*much,9.*much,0.),ends));
    let run=fract(sheet);
    return vec2(min(run/.86,(1.-run)/.14)*much,1.-smoothstep(.04,.20,run))*broken;
}
// Height in a bed of sandstone, along the thin layers in it. The wind laid them down on
// the slope of a dune, and each dune leaned its own way. After it 0 where one ends.
var<private> dune:vec2<f32>;

// Colour of the beds, which stays readable from far off, and a slow noise.
// Water runs only where the face is `steep`.
fn stone_bed(q:vec3<f32>,code:vec2<f32>,steep:f32)->vec4<f32>{
    let kind=rock_kind(code);
    let broad=stone_noise(q,5.);
    let warp=stone_noise(q+vec3(7.,3.,1.),20.);
    // Rain leaves dark streaks down the face.
    let streak=stone_noise(q*vec3(1.,.09,1.),60.);
    // Beds dip gently and swell.
    var bed=q.y*.62+3.1*broad+1.1*warp;
    if kind==SANDSTONE {bed=q.y*1.15+2.2*broad+.5*warp;}
    let run=fract(bed);
    let layer=floor(bed);
    let own=stone_cell(vec3(3.,layer,5.),64.);
    let tone=mix(own,stone_cell(vec3(3.,layer+1.,5.),64.),smoothstep(.80,1.,run));
    var color=vec3(0.);
    switch kind {
        case 1: {
            // Iron and lime took turns. Each bed was blown together from thin
            // layers that lie aslant in it.
            color=mix(vec3(.535,.300,.190),vec3(.665,.455,.300),tone.x);
            color=mix(color,vec3(.385,.185,.125),.8*smoothstep(.62,.80,tone.y));
            color=mix(color,vec3(.720,.610,.460),smoothstep(.76,.90,tone.z));
            let bands=stone_cell(vec3(9.,floor(bed*3.7),5.),64.).x;
            let slope=sin(.6283185*q.x+6.*own.x)+sin(.6283185*q.z+6.*own.z);
            dune=vec2(q.y+1.1*(own.y-.5)*slope+.16*warp,smoothstep(0.,.04,min(run,1.-run)));
            let thin=stone_noise(vec3(q.x,dune.x*9.,q.z),10.);
            color*=(.86+.20*bands)*(.84+.26*thin)*(.84+.24*streak);
        }
        case 2: {
            let sheet=stone_noise(vec3(q.x*.5,slate_sheet(q)*22.,q.z*.5),20.);
            color=mix(vec3(.175,.172,.168),vec3(.345,.338,.325),sheet);
            // Some of it is flushed with purple, some with green.
            color*=mix(vec3(1.),vec3(1.02,.97,1.02),smoothstep(.50,.68,broad+.2*(warp-.5)));
            color*=mix(vec3(1.),vec3(.95,1.02,.98),smoothstep(.50,.32,broad+.2*(warp-.5)));
            // Water that seeps out between the sheets leaves rust.
            let seep=stone_noise(vec3(q.x,slate_sheet(q)*5.,q.z),30.);
            color=mix(color,vec3(.330,.215,.120),.60*smoothstep(.60,.78,.7*seep+.3*streak));
            color*=.78+.44*streak;
        }
        case 3: {
            let column=stone_noise(q*vec3(1.,.02,1.),64.);
            color=mix(vec3(.135,.138,.146),vec3(.285,.277,.270),.55*column+.45*tone.x);
            // Lichen, where the rain runs seldom.
            color=mix(color,vec3(.340,.335,.285),.55*smoothstep(.55,.75,.6*warp+.4*stone_noise(q+vec3(0.,31.,0.),150.))*(1.-streak));
            // Rust, where water has stood in the cracks.
            let rust=stone_noise(q*vec3(1.,.4,1.)+vec3(0.,47.,0.),190.);
            color=mix(color,vec3(.215,.135,.085),.50*smoothstep(.56,.80,.35*streak+.25*warp+.40*rust));
        }
        default: {
            // Pale, and flushed with pink where the feldspar gathers. Water
            // leaves black curtains on it, and shells of it have come away.
            color=mix(vec3(.420,.410,.400),vec3(.600,.575,.540),.25*tone.x+.75*broad);
            color=mix(color,vec3(.570,.450,.395),.65*smoothstep(.40,.72,.65*broad+.35*warp));
            color*=.90+.20*streak;
            let curtain=stone_noise(q*vec3(1.,.035,1.)+vec3(0.,5.,0.),40.);
            color*=1.-.62*steep*smoothstep(.58,.74,.7*curtain+.3*streak);
        }
    }
    return vec4(color,warp);
}
// Granite cooled slowly, deep down, so its crystals had time to grow: pink and
// cream feldspar, grey quartz between it, and flakes of black mica. A few
// feldspars are as long as a finger. Returns relief and gloss.
fn granite_crystals(q:vec3<f32>,away:f32,color:ptr<function,vec3<f32>>)->vec2<f32>{
    var gloss=0.;
    var relief=0.;
    let base=*color;
    // Dark clots, which are what shows of the mica from far off.
    let clot=stone_noise(q+vec3(0.,23.,0.),230.);
    *color*=1.-.34*smoothstep(.60,.80,clot)*(1.-smoothstep(20.,60.,away));
    let near=1.-smoothstep(5.,17.,away);
    if near>0. {
        let grain=stone_blocks(q+.006*sin(q.yzx*71.),1500.);
        let what=grain.y;
        var crystal=base*1.12;
        if what<.36 {crystal=base*vec3(1.22,1.02,.93);}
        else if what<.62 {crystal=mix(base*.72,vec3(.33,.34,.36),.6)*(.85+.3*grain.z); gloss=.30;}
        else if what>.89 {crystal=base*.26; gloss=.40;}
        crystal*=.86+.28*grain.w;
        // A crystal meets the next one without a gap.
        let whole=mix(.55,.85,smoothstep(0.,.12,grain.x));
        *color=mix(*color,crystal,whole*near);
        gloss*=near;
    }
    let far=1.-smoothstep(22.,46.,away);
    if far>0. {
        let big=stone_blocks(q*vec3(1.,.72,1.)+.012*sin(q.zxy*33.),520.);
        let body=smoothstep(.12,.26,big.x)*step(.89,big.y);
        let pale=mix(vec3(.66,.45,.38),vec3(.68,.61,.54),step(.6,big.z))*(.84+.24*big.w);
        *color=mix(*color,pale,.70*body*far);
        gloss=mix(gloss,.20,body*far);
        relief+=.004*body*(1.-smoothstep(6.,14.,away));
    }
    return vec2(relief,gloss);
}
// Old cracks that quartz has filled, as in Ravine by Diffusion Studio: two sets of planes
// that cross, few of them open, and those only in parts. How much of a pixel is filled.
// `warp` is a noise of metres, `swell` one of a few decimetres, and `rag` of centimetres.
fn vein(q:vec3<f32>,warp:f32,swell:f32,rag:f32,away:f32)->f32{
    let pixel=.0013*away;
    var most=0.;
    for(var k=0;k<2;k++){
        // Whole numbers of planes go into a room.
        let lie=array(vec3(.60,.35,.30),vec3(-.25,.42,.50))[k];
        let at=dot(q,lie)+.55*warp+.06*swell+.022*rag;
        let own=stone_cell(vec3(floor(at),23.,f32(k)),array(12.,10.)[k]);
        if own.x>.36 {continue;}
        let far=abs(fract(at)-.5)/length(lie);
        let wide=(.010+.034*own.y)*(smoothstep(.30,.66,swell+.4*(own.z-.5))+.5*(rag-.5));
        most=max(most,(1.-smoothstep(-pixel,pixel,far-wide))*clamp(2.*wide/pixel,0.,1.));
    }
    return most;
}
fn bedrock(q:vec3<f32>,code:vec2<f32>,n:vec3<f32>,away:f32,wet:f32)->Stone{
    let kind=rock_kind(code);
    let close=1.-smoothstep(14.,46.,away);
    let bed=stone_bed(q,code,1.-smoothstep(.25,.65,abs(n.y)));
    let warp=bed.w;
    let grain=stone_noise(q,120.);
    let grits=stone_grit(q,away);
    let grit=grits.x;
    let bent=q+.8*(vec3(warp,stone_noise(q+vec3(0.,61.,0.),28.),stone_noise(q+vec3(0.,83.,0.),20.))-.5)+.07*grit;
    // Upright blocks, split again into smaller ones. How a rock breaks is
    // what tells it from the others close by.
    var broken=bent*vec3(1.,.62,1.);
    var split=48.;
    var facets=vec2(.95,.62);
    var joints=vec2(1.,1.);
    switch kind {
        case 1: {
            broken=bent*vec3(.55,.30,.55);
            split=32.;
            facets=vec2(.20,.10);
            joints=vec2(.85,.25);
        }
        case 2: {
            let sheet=slate_sheet(q+.35*(bent-q));
            broken=vec3(bent.x*.7,sheet*13.,bent.z*.7);
            facets=vec2(.62,.42);
            joints=vec2(.9,1.3);
        }
        case 3: {
            // Each column cooled in one piece and cracked across.
            let column=basalt_column(q.xz);
            let turn=stone_cell(vec3(column.x*1.6,7.,column.y),64.);
            broken=vec3(q.x*.3,(q.y+.12*(warp-.5)+(turn.x-.5)*dot(q.xz-column,vec2(.3)))*3.2+17.*turn.y,q.z*.3);
            facets=vec2(.26,.20);
            joints=vec2(.55,.8);
        }
        default: {
            // Few joints, far apart, and smooth faces between them.
            broken=bent*vec3(.62,.50,.62);
            split=20.;
            facets=vec2(.16,.10);
            joints=vec2(1.25,.55);
        }
    }
    let large=stone_blocks(broken,16.);
    let small=stone_blocks(broken*vec3(1.,1.35,1.)+large.yzw*3.,split);
    // Only some joints have opened.
    let fissure=(1.-smoothstep(.004,.030,large.x))*smoothstep(.44,.60,warp*.5+grain*.5)*joints.x;
    let hairline=(1.-smoothstep(.002,.034,small.x))*smoothstep(.5,.66,grain)*close*joints.y;

    let smooth_=select(1.,.45,kind==SANDSTONE);
    var color=bed.rgb*(1.+smooth_*(.22*large.y-.14)*(1.+.16*(small.y-.5)));
    color*=.86+.28*grain+.72*grit*smooth_;
    var crystals=vec2(0.,0.); // relief and gloss
    if kind==GRANITE {crystals=granite_crystals(q,away,&color);}
    var filled=0.;
    if kind==SLATE {
        filled=vein(q,warp,grain,stone_noise(q+vec3(0.,13.,0.),700.),away)*(1.-smoothstep(30.,60.,away));
        color=mix(color,vec3(.61,.585,.54)*(.55+.55*grain+.45*grit),.90*filled);
    }
    let open=smoothstep(.05,.75,n.y);
    // Little grows on dry sandstone, and most on old lava.
    let fertile=array(-.05,-.13,0.,.05)[kind];
    let lichen=smoothstep(.58,.66,.55*grain+.45*warp+.16*open-.05+.20*grit+fertile);
    var crust=mix(vec3(.43,.43,.27),vec3(.55,.53,.46),small.z);
    if kind==SLATE || kind==BASALT {crust=mix(vec3(.46,.47,.42),vec3(.42,.30,.12),step(.80,small.z));}
    color=mix(color,crust,.42*lichen);
    let damp=.5*warp+.5*grain+.26*open+fertile;
    let moss=smoothstep(.62,.72,damp+.24*grit)*open;
    var shoots=vec3(0.,0.,.5);
    let singly=1.-smoothstep(1.5,4.5,away);
    if moss*singly>0. {shoots=mix(shoots,moss_shoots(q.xz),singly);}
    color=mix(color,vec3(.115,.155,.055)*(1.+1.1*grit)*(.10+1.8*shoots.z),.8*moss);
    color*=(1.-.66*fissure)*(1.-.35*hairline)*(1.-.42*wet);

    var stone:Stone;
    stone.color=color;
    stone.tilt=.75*((large.yzw-.5)*facets.x+(small.yzw-.5)*facets.y*close)*(1.-.6*moss)
        +.45*moss*vec3(shoots.x,0.,shoots.y);
    var gritty=.030*smooth_; // metres
    stone.relief=.026*close*grain*smooth_-.05*fissure-.012*hairline;
    if kind==GRANITE {
        // The edges of a block have gone round.
        gritty=.008;
        stone.relief=close*(.018*grain+crystals.x)-.16*close*pow(1.-smoothstep(0.,.17,large.x),2.)-.05*fissure;
    }
    if kind==SANDSTONE {
        // Wind wears the soft layers back.
        let layer=stone_noise(vec3(q.x*.3+3.*warp,q.y*4.6+4.4*warp,q.z*.3),20.);
        stone.relief+=.07*layer*close;
        // Thin ones, of coarse sand and fine by turns.
        let near=1.-smoothstep(vec2(4.,1.6),vec2(12.,5.),vec2(away));
        if near.x>0. {
            let coarse=stone_noise(vec3(q.x,dune.x*16.,q.z),50.);
            let fine=stone_noise(vec3(q.z,dune.x*16.,q.x),160.);
            stone.color*=1.+(.34*near.x*(coarse-.5)+.26*near.y*(fine-.5))*(1.-moss);
            stone.relief+=(.010*near.x*coarse+.004*near.y*fine)*dune.y;
        }
    }
    if kind==SLATE {
        // The relief goes before its edges are finer than the pixels.
        let near=1.-smoothstep(vec4(14.,6.,4.,1.5),vec4(40.,14.,12.,4.),vec4(away));
        if near.x>0. {
            let thick=cleaved(q,14.,44.);
            let thin=cleaved(q,56.,90.);
            stone.relief+=.050*near.y*thick.x+.012*near.w*thin.x;
            stone.color*=(1.-.60*near.x*thick.y)*(1.-.40*near.z*thin.y);
        }
    }
    // Quartz outlasts the rock.
    stone.relief+=.010*filled*(1.-smoothstep(3.,9.,away));
    // Moss swells into cushions that are steep at the rim. The round is Overclock.js's,
    // https://github.com/Cookiebubba/Overclock.js (MIT).
    let cushion=clamp((damp-.63)*4.,0.,1.)*open;
    stone.relief+=.024*close*sqrt(cushion*(2.-cushion));
    stone.grit=gritty*grits.yzw;
    stone.rough=clamp(select(.86,.62,kind==SLATE)-.18*grit-.16*wet-(crystals.y+.25*filled)*(1.-moss),.30,.97);
    return stone;
}
// A stone that water has rolled smooth. It is lighter or darker than others, and its layers
// `lean` some way of their own: two numbers from 0 to 1.
fn rolled_stone(q:vec3<f32>,code:vec2<f32>,n:vec3<f32>,away:f32,wet:f32,lean:vec2<f32>)->Stone{
    // All of it is finer than on a cliff.
    var stone=bedrock(2.4*q+vec3(0.,dot(q.xz,6.*lean-3.),0.),code,n,2.4*away,wet);
    stone.tilt*=.35; stone.relief*=.15; stone.grit*=.55; stone.rough*=.85;
    stone.color*=.70+.55*fract(7.*(lean.x+lean.y));
    return stone;
}
// Tilt a view-space normal by the relief's screen derivatives.
fn stone_face(n:vec3<f32>,at:vec3<f32>,relief:f32,strength:f32)->vec3<f32>{
    let dx=dpdx(at); let dy=dpdy(at);
    let r=cross(dy,n); let s=cross(n,dx);
    let det=dot(dx,r);
    let slope=sign(det)*(dpdxFine(relief)*r+dpdyFine(relief)*s);
    let tilt=slope/max(abs(det),1.e-9);
    let steep=length(tilt);
    return normalize(n-tilt*strength*min(1.,1.6/max(steep,1.e-6)));
}
// How much a laser charred a place, and how hot that still is. `built` is the same
// place where it does not move.
fn burn(at:vec3<f32>,built:vec3<f32>)->vec2<f32>{
    var most=vec2(0.);
    for(var i=0;i<24;i++){
        let mark=climate.burns[i];
        if mark.w<=0. {break;}
        // A face may lie a little deeper than where the room says that it was hit.
        let far=max(distance(at,mark.xyz)-.04,0.);
        if far>.13 {continue;}
        let age=mark.w-1.;
        let fray=.05*(stone_noise(built,1100.)-.5)+.03*(stone_noise(built,3600.)-.5);
        let char_=(1.-smoothstep(.0,.09,far+fray))*(1.-smoothstep(90.,120.,age));
        most=max(most,vec2(char_,(1.-smoothstep(.0,.025+.03*exp(-2.*age),far+.6*fray))*exp(-1.7*age)));
    }
    return most;
}
// It is black there, and brown around it.
fn scorched(color:vec3<f32>,much:f32)->vec3<f32>{
    let brown=color*mix(vec3(1.),vec3(.40,.25,.15),smoothstep(0.,.45,much));
    return mix(brown,vec3(.016,.014,.013),.93*smoothstep(.40,.80,much));
}

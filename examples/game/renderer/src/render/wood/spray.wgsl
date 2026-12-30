// Leaves of a tree, cut out of flat sprays (trees.rs). Their UV runs across the
// spray, with 8 more for each one, and along it from its foot; a spray is 3.2
// long and 2.4 wide. Wood has a negative length. The shadow pass cuts them the
// same way, so that the sun comes through between the leaves.
const FERN=8;
const CREEPER=9;

// The wind takes a tree from the ground of its room up.
// The boughs that let go of their snow (bough.rs), two rows each: where one begins and since
// when it is bare, then its end and how bare it is still. Here is how far out along one of
// them a place is, how far beside it in halves of its width, and how far above.
fn beside(p:vec3<f32>,k:i32)->vec3<f32>{
    let foot=u.custom[k].xyz;
    let way=u.custom[k+1].xyz-foot;
    let along=clamp(dot(p-foot,way)/dot(way,way),0.,1.);
    let off=p-foot-along*way;
    return vec3(along,length(off.xz)/(.05+.42*length(way)),off.y);
}
const FALLS=14;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let breeze=u.custom[1];
    let phase=breeze.x+dot(p.xz,vec2(.31,-.19));
    let lever=clamp((p.y-breeze.w-1.)/9.,0.,1.);
    let gust=.56+.34*sin(phase)+.23*sin(phase*2.+p.y*.54);
    var shift=vec3(breeze.y,0.,breeze.z)*lever*lever*gust*.8;
    if uv.y>0. {
        let flutter=sin(phase*4.+p.x*2.7+p.z*1.8+p.y*2.4)*uv.y*.045*(.3+length(breeze.yz));
        shift+=vec3(-breeze.z*.3,1.,breeze.y*.3)*flutter;
        // A bough springs up when its load is gone, and swings for a while.
        for(var k=2;k<FALLS && u.custom[k].w>0.;k+=2){
            let at=beside(p,k);
            let own=(1.-smoothstep(.8,1.4,at.y))*(1.-smoothstep(.2,.45,abs(at.z)));
            let t=u.custom[k].w;
            shift.y+=own*at.x*at.x*(.09*u.custom[k+1].w*smoothstep(0.,.35,t)+.15*exp(-1.5*t)*sin(11.*t));
        }
    }
    return p+shift;
}
// In winter only the twigs are left of a spray.
fn winter()->bool{return u.custom[0].x>.5;}
fn bare(kind:i32)->bool{return winter() && kind<6;}
struct Twig {
    // How far inside of a twig or a leaf (negative: outside), in units of the UV.
    inside:f32,
    wood:f32,
    // How bright the leaf is, with its midrib dark, and its random number.
    tone:f32,
    key:f32,
}
fn plant_kind(uv:vec2<f32>)->i32{return i32(floor(uv.x*.125+.5)/64.);}

// The frond of a fern, a unit long: pairs of toothed leaflets on a stalk. From afar one
// pair stands for two or four.
const FROND=.21;
fn frond(uv:vec2<f32>,fine:f32)->Twig{
    let pairs=19.*exp2(-clamp(ceil(log2(max(fine*57.,1.))),0.,2.));
    let key=floor(uv.x*.125+.5);
    let s=uv.y;
    let x=(uv.x-8.*key+.10*sin(s*2.6+key)*s)*FROND;
    let out=abs(x);
    let stalk=.0085-.006*s-out;
    let k=clamp((s-.10)/.90,0.,1.);
    let long=.20*pow(sin(3.1416*pow(k,.62)),.75);
    let q=(s-out*.42)*pairs+.5*step(0.,x);
    let j=floor(q);
    let tip=out/max(long,.001);
    let teeth=.09*mix(abs(fract(out*62.)-.5),.25,smoothstep(.002,.006,fine));
    let wide=.46*pow(max(1.-tip,0.),.55)-teeth;
    let on=min(min((wide-abs(fract(q)-.5))/pairs,s-.10),(.93+.12*leaf_hash(vec2(j+40.*step(0.,x),key))-tip)*long);
    let vein=smoothstep(0.,.10,abs(fract(q)-.5));
    return Twig(max(stalk,on),step(on,stalk)*.6,(.35+.45*leaf_hash(vec2(j,key+3.)))*(.6+.4*vein),0.);
}
// How far a shoot goes that leaves the stem so far from its foot.
fn shoot_length(start:f32,wide:f32,top:f32)->f32{
    let k=clamp(start/3.2,0.,1.);
    return wide*pow(max(sin(3.1416*pow(k*.90+.07,top)),0.),.7);
}
// How far inside of the wood between the leaves: a stem from which shoots leave to both
// sides in turn, so far apart. No twig is straight, and no two run side by side for long.
fn twigs(at:vec2<f32>,key:f32,apart:f32)->f32{
    let sway=vec2(leaf_noise(at*1.3+key*5.),leaf_noise(at*1.3-key*3.))-.5;
    let along=at.y+.24*sway.y;
    let bent=at.x+.20*sway.x*min(at.y,1.)+.02*sin(along*5.+key)*min(along,1.);
    let side=step(0.,bent);
    let out=abs(bent);
    let stem=min(.013-.0035*along-out,2.4-along);
    let foot=(along-out*.9)/apart+.5*side;
    let i=floor(foot);
    let start=(i-.5*side+.5)*apart;
    let t=out*1.345;
    let long=min(shoot_length(start,1.62,.75)*(.45+.70*leaf_hash(vec2(i*2.+side,key))),(3.16-start)*1.45);
    // Leaves hide the ends of the others.
    if start<.08 || t>long*.6 {return stem;}
    let off=(fract(foot)-.5)*apart*.743;
    return max(stem,.0055*(1.2-t/max(long,.1))-abs(off));
}
// How much thicker the snow on them makes twigs.
var<private> load:f32=0.;
// How far inside of a round piece of wood is a place `off` its middle. Where it would be
// finer than a pixel it is drawn as wide as one, and more than as many fewer are left:
// from afar a crown is a lace of some dark lines, and not a grey mist.
fn thin(half_:f32,off:f32,fine:f32,key:f32)->f32{
    let half=half_+load;
    let wide=max(half,.5*fine);
    return wide*clamp(12.*(pow(max(half,0.)/wide,1.5)-key),-1.,1.)-off;
}
// The same for a spray in winter. Its shoots leave the stem at a narrow angle and bend
// upward. There are two sets of them, so that they cross.
fn lace(at:vec2<f32>,key:f32,apart:f32,fine:f32)->f32{
    let sway=vec2(leaf_noise(at*1.3+key*5.),leaf_noise(at*1.3-key*3.))-.5;
    let along=at.y+.24*sway.y;
    let bent=at.x+(.30*sway.x+.07*sin(along*2.3+key))*min(at.y,1.);
    let side=step(0.,bent);
    let out=abs(bent);
    var inside=min(thin(.013-.0035*along,out,fine,0.),3.05-along);
    for(var k=0.;k<2.;k+=1.){
        let wide=apart*(1.5+.5*k);
        let climb=1.05+.55*k;
        let foot=(along-out*(climb+.6*out))/wide+.5*side+.31*k;
        let i=floor(foot);
        let start=(i-.5*side+.5-.31*k)*wide;
        if start<.05 {continue;}
        let id=vec2(i*2.+side+50.*k,key);
        let own=leaf_hash(id+31.);
        let long=min(shoot_length(start,1.75,.75)*(.35+.75*leaf_hash(id)),(3.1-start)*1.2);
        // The way along the shoot, and off it.
        let steep=climb+1.2*out;
        let slope=1./sqrt(1.+steep*steep);
        let beyond=(fract(foot)-.5-.45*(leaf_hash(id+11.)-.5))*wide*slope;
        let t=out/slope+beyond*steep;
        let off=beyond+.022*sin(t*7.+own*40.)*clamp(t,0.,1.);
        let beside=abs(off);
        let shoot=thin(.0062*(1.15-t/max(long,.1)),beside,fine,own);
        // Twigs leave that at uneven distances.
        let gap=wide*(.24+.30*own);
        let twig=(t-beside*1.5)/gap+.5*step(0.,off);
        let one=vec2(floor(twig)+40.*step(0.,off),id.x+key*17.3);
        let reach=min((long-t)*.9,wide*slope*.62)*min(2.2*leaf_hash(one)-.6,1.);
        let middle=abs(fract(twig)-.5-.5*(leaf_hash(one+5.)-.5))*gap*.55;
        let fork=thin(.0036,middle,fine,max(own,leaf_hash(one+7.)));
        inside=max(inside,min(max(shoot,min(fork,reach-beside)),long-t));
    }
    return inside;
}
// Shoots of a conifer, each with twigs in a fishbone, and needles all around the
// twigs that point forward. The habit: how far shoots stand apart, how far twigs
// do, how long a needle is, and how thick.
fn needled(across_:f32,along_:f32,key:f32,habit:vec4<f32>,fine:f32)->Twig{
    let at=vec2(across_,along_);
    let sway=vec2(leaf_noise(at*1.5+key*5.),leaf_noise(at*1.5-key*3.))-.5;
    let across=across_+.30*sway.x*min(along_,1.);
    let along=along_+.40*sway.y;
    let bent=across+.06*sin(along*2.3+key)*min(along,1.);
    let side=step(0.,bent);
    let out=abs(bent);
    let foot=(along-out*.72)/habit.x+.5*side;
    let i=floor(foot);
    let shoot=vec2(i*2.+side,key);
    let start=(i-.5*side+.5)*habit.x;
    let long=min(shoot_length(start,1.42,.60)*(.38+.78*leaf_hash(shoot)),(3.2-start)*1.3);
    let t=out*1.232;
    let off=(fract(foot)-.5)*habit.x*.81+.02*sin(t*6.+shoot.x*2.7);
    // Twigs of a shoot get shorter to its tip.
    let beside=abs(off);
    // They stand at uneven distances and bend.
    let twig=(t-beside*(.75+.5*beside/habit.x))/habit.y+.5*step(0.,off)+.30*sin(t*17.+shoot.x*4.1);
    let j=floor(twig);
    let id=vec2(j+40.*step(0.,off),shoot.x+shoot.y*17.3);
    let left=long-(j+.5)*habit.y;
    let reach=min(left*.50,habit.x*.52)*(.25+.95*leaf_hash(id));
    let axis=abs(fract(twig)-.5)*habit.y*.80;
    let u_=beside*1.25;
    let thick=habit.z*(.75+.5*leaf_hash(id+3.));
    // The end of a twig, and of the needles that stand on it.
    let body=min(thick-axis,reach+habit.z*.5-u_-axis*.5);
    let row=(u_-axis*.9)/habit.w;
    let one=leaf_hash(vec2(floor(row),id.x+id.y));
    let needle=(.33-abs(fract(row)-.5))*habit.w;
    let stem=min(habit.z*(.7+.4*one)-out,min(along-.05,3.1-along));
    let leaf=max(min(body-.3*one*habit.z,mix(needle,body,smoothstep(.15,.45,fine/habit.w))),stem);
    let wood=max(.018-.005*along-out,min(.007-beside,long-t));
    return Twig(max(wood,leaf),step(max(leaf,.0),wood),mix(leaf_hash(id+11.),one,.4)*(.55+.45*smoothstep(0.,thick,axis)),one);
}
// The needles of a pine stand in brushes around the ends of its twigs, and those are
// bare between them. From afar one brush stands for several, and one needle too. None
// reaches beyond the four cells around a place.
fn brushes(at:vec2<f32>,key:f32,fine:f32)->Twig{
    let cell=.17*exp2(ceil(log2(max(fine*6./.17,1.))));
    let needles=clamp(exp2(floor(log2(2.2*cell/fine))),8.,64.);
    let shift=vec2(37.*key,0.);
    let p=(at+shift)/cell;
    let corner=floor(p-.5);
    var top=Twig(-1.,0.,0.,0.);
    for(var k=0;k<4;k++){
        let one=corner+vec2(f32(k&1),f32(k>>1u));
        let id=leaf_hash(one);
        let middle=one+.5+.4*(vec2(fract(id*57.3),fract(id*131.7))-.5);
        let twig=middle*cell-shift;
        let out=length(p-middle);
        if id<.22 || out>.80 || (top.inside>0. && id<top.key) || twig.y<.15 || twig.y>3.1
            || abs(twig.x)>max(shoot_length(twig.y,1.25,.60),.25) {continue;}
        let turn=atan2(p.y-middle.y,p.x-middle.x)*needles/6.28319+40.*id;
        // The count starts over somewhere on the way round, and a needle may stand there.
        let own=leaf_hash(vec2(floor(turn)-needles*floor(floor(turn)/needles),one.x+91.*one.y));
        let left=.40+.40*own-out;
        // They get thinner to their points.
        let inside=min(left,(.27-.17*out-abs(fract(turn)-.5))*out*6.28319/needles+.02);
        // Needles have no soft rim: it would fill the gaps, which are two pixels wide.
        if inside>0. {top=Twig(inside*cell,0.,clamp(.05+.75*out+.35*id+.25*(own-.5),0.,1.),id);}
    }
    if top.inside>0. || fine>.03 {return top;}
    return Twig(twigs(at,key,.30),1.,.5,0.);
}
// Leaves or tufts strewn over a grid, one in each cell, that lie over one another.
struct Fleck {
    // How far inside of the topmost one, in cells, its random number and its middle.
    inside:f32,
    key:f32,
    middle:vec2<f32>,
    // Where on it, along its midrib and across.
    at:vec2<f32>,
}
// The leaf of a fig: how far inside of its five round lobes a place is that is so far along
// the midrib from its foot and beside it, for a leaf 1 long, and how far from a vein.
fn palm(at:vec2<f32>)->vec2<f32>{
    let q=vec2(at.x,abs(at.y));
    var way=vec3(1.,0.,1.);
    if q.y>.45*q.x {way=vec3(.66,.75,.88);}
    if q.x<.30*q.y {way=vec3(-.13,.99,.60);}
    let along=dot(q,way.xy);
    let off=abs(q.x*way.y-q.y*way.x);
    let lobe=.165*(1.-length(vec2((along/way.z-.60)/.40,off/.165)));
    let twig=abs(fract((along-.7*off)*7.)-.5)*.14;
    return vec2(max(lobe,.29-length(q-vec2(.20,0.))),min(off,twig+.004));
}
// Each is as wide as `size` to both ends, pointed if it is slim, and turned any way
// by its share of `loose`.
fn fleck(p:vec2<f32>,size:f32,slim:f32,lobes:f32,loose:f32)->Fleck{
    let corner=floor(p-.5);
    var top=Fleck(-1.,0.,p,vec2(0.));
    for(var k=0;k<4;k++){
        let cell=corner+vec2(f32(k&1),f32(k>>1u));
        let key=leaf_hash(cell);
        let place=vec2(fract(key*57.3),fract(key*131.7));
        let middle=cell+.5+.8*(place-.5);
        let turn=(key-.5)*39.*loose;
        let way=vec2(cos(turn),sin(turn));
        let d=p-middle;
        let q=vec2(dot(d,way),d.x*way.y-d.y*way.x);
        let long=size*(.8+.4*place.x);
        let bend=.5*long*(slim-1./slim);
        var inside=bend+long/slim-length(vec2(q.x,bend+abs(q.y)*(1.+lobes*(1.-abs(sin(q.x*9.))))));
        if lobes>=1. {inside=palm((q+vec2(size,0.))/(2.*size)).x*2.*size;}
        if select(inside>top.inside,key>top.key || top.inside<=0.,inside>0.) {top=Fleck(inside,key,middle,q);}
    }
    return top;
}
// The leaves of a spray stand in small tufts. From afar each stands for several, so
// that none is smaller than about two pixels. The habit: how big a leaf is, how much
// longer than wide, how deep its lobes are and how far shoots stand apart.
const TUFT=.42;
fn strewn(uv:vec2<f32>,fine:f32,habit:vec4<f32>,conifer:bool)->Twig{
    let number=floor(uv.x*.125+.5);
    let shift=vec2(37.*(number%64.),0.);
    let at=vec2(uv.x-8.*number,uv.y);
    // Those of a conifer lie along its shoots.
    let lean=select(0.,.72*sign(at.x),conifer);
    let cell=habit.x*exp2(ceil(log2(max(fine*1.5/habit.x,1.))));
    let leaf=fleck((vec2(at.x,at.y-lean*at.x)+shift)/cell,select(.68,.95,conifer),habit.y,habit.z,select(1.,.03,conifer));
    // A leaf is there if its tuft is.
    let tuft=fleck(leaf.middle*cell/TUFT,select(.60,.72,conifer),1.,0.,1.);
    let middle=tuft.middle*TUFT-shift;
    let along=middle.y+lean*middle.x;
    let wide=select(max(shoot_length(along,1.15,.78),.35),shoot_length(along,1.05,.60),conifer);
    let whole=tuft.inside-.28*fract(leaf.key*17.3)-.8*max(abs(middle.x)/max(wide,.05)-.75,0.);
    let blade=select(-1.,leaf.inside*cell,whole>0. && along<3.2);
    // It is folded along its midrib, and veins leave that to both sides.
    let off=abs(leaf.at.y);
    var vein=min(off,abs(fract((leaf.at.x-.8*off)*6.)-.5)*.16+.006);
    if habit.z>=1. {vein=palm((leaf.at+vec2(.68,0.))/1.36).y;}
    // The skin sinks a little toward them, and they are pale.
    let close=smoothstep(.12,.04,fine/cell);
    let fold=(.94+.12*step(0.,leaf.at.y))*(1.+close*(.24*smoothstep(.014,.004,vein)-.10*smoothstep(.05,.012,vein)));
    let tone=clamp(.55*leaf.key+.25*tuft.key+.5*whole,0.,1.)*fold;
    // Near the eye wood shows between the leaves, but does not stick out of them.
    if conifer || fine>.03 || blade>0. || whole<-.12 {return Twig(blade,0.,tone,leaf.key);}
    return Twig(twigs(at,number%64.,habit.w),1.,.5,0.);
}
// The leaves of ivy hang over one another like tiles, their tips along the spray. From afar
// each stands for several.
fn tiled(at:vec2<f32>,key:f32,fine:f32)->Twig{
    let cell=.36*exp2(ceil(log2(max(fine*3.5,1.))));
    let p=(at+vec2(37.*key,0.))/cell;
    let corner=floor(p-.5);
    var top=Twig(-1.,0.,0.,-1.);
    for(var k=0;k<4;k++){
        let one=corner+vec2(f32(k&1),f32(k>>1u));
        let id=leaf_hash(one);
        let place=vec2(fract(id*57.3),fract(id*131.7));
        let middle=one+.5+.7*(place-.5);
        let there=middle*cell-vec2(37.*key,0.);
        let d=p-middle;
        // The spray is ragged: fewer leaves grow at its rim.
        if dot(d,d)>.8 || id*.5+.85*abs(there.x)>.42+shoot_length(there.y,.75,.9) {continue;}
        let turn=1.9*(fract(id*17.3)-.5);
        let size=.62+.22*place.x;
        let q=vec2(d.x*cos(turn)-d.y*sin(turn),d.x*sin(turn)+d.y*cos(turn))/size;
        let leaf=cut_leaf(IVY,vec2(q.x,(q.y+.5)*LONG*.9),id*9.);
        let inside=leaf.inside*size*.5*cell;
        // The lower one lies on top.
        if select(inside>top.inside,id>top.key || top.inside<=0.,inside>0.) {
            top=Twig(inside,0.,clamp((.25+.55*fract(id*7.9)+.45*leaf.vein)*(.55+.45*leaf.quilt),0.,1.),id);
        }
    }
    return top;
}
// What of a spray is at this place, for a pixel so `fine`.
fn spray(uv:vec2<f32>,fine:f32)->Twig{
    let number=floor(uv.x*.125+.5);
    let key=number%64.;
    let kind=plant_kind(uv);
    if kind==FERN {return frond(uv,fine);}
    if kind==CREEPER {return tiled(vec2(uv.x-8.*number,uv.y),key,fine);}
    var habit=vec4(.125,1.4,0.,.30);
    switch kind {
        case 2: {habit=vec4(.135,1.7,.9,.27);}
        case 3: {habit=vec4(.095,1.35,0.,.23);}
        case 4: {habit=vec4(.070,2.2,0.,.24);}
        case 5: {habit=vec4(.230,1.2,1.,.42);}
        case 7: {habit=vec4(.32,.046,.0135,.009);}
        default: {}
    }
    // Some sprays bear leaves only.
    if bare(kind) && leaf_hash(vec2(key,3.))<.4 {return Twig(-1.,1.,.5,0.);}
    if bare(kind) {return Twig(lace(vec2(uv.x-8.*number,uv.y),key,habit.w,fine),1.,.5,0.);}
    if kind<6 {return strewn(uv,fine,habit,false);}
    if kind==6 {return brushes(vec2(uv.x-8.*number,uv.y),key,fine);}
    if fine<.034 {return needled(uv.x-8.*number,uv.y,key,habit,fine);}
    return strewn(uv,fine,vec4(.10,2.7,0.,0.),true);
}

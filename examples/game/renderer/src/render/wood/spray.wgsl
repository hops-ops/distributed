// Leaves of a tree, cut out of flat sprays (trees.rs). Their UV runs across the
// spray, with 8 more for each one, and along it from its foot; a spray is 3.2
// long and 2.4 wide. Wood has a negative length. The shadow pass cuts them the
// same way, so that the sun comes through between the leaves.
const FERN=8;

// The wind takes a tree from the ground of its room up.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let breeze=u.custom[1];
    let phase=breeze.x+dot(p.xz,vec2(.31,-.19));
    let lever=clamp((p.y-breeze.w-1.)/9.,0.,1.);
    let gust=.56+.34*sin(phase)+.23*sin(phase*2.+p.y*.54);
    var shift=vec3(breeze.y,0.,breeze.z)*lever*lever*gust*.8;
    if uv.y>0. {
        let flutter=sin(phase*4.+p.x*2.7+p.z*1.8+p.y*2.4)*uv.y*.045*(.3+length(breeze.yz));
        shift+=vec3(-breeze.z*.3,1.,breeze.y*.3)*flutter;
    }
    return p+shift;
}
// In winter only the twigs are left of a spray.
fn bare(kind:i32)->bool{return u.custom[0].x>.5 && kind<6;}
struct Twig {
    // How far inside of a twig or a leaf (negative: outside), in units of the UV.
    inside:f32,
    wood:f32,
    // A random number of the leaf, with its midrib dark.
    tone:f32,
}
fn plant_kind(uv:vec2<f32>)->i32{return i32(floor(uv.x*.125+.5)/64.);}

// The frond of a fern, a unit long: pairs of toothed leaflets on a stalk.
fn frond(uv:vec2<f32>)->Twig{
    let key=floor(uv.x*.125+.5);
    let s=uv.y;
    let x=(uv.x-8.*key+.10*sin(s*2.6+key)*s)*.21;
    let out=abs(x);
    let stalk=.0085-.006*s-out;
    let k=clamp((s-.10)/.90,0.,1.);
    let long=.20*pow(sin(3.1416*pow(k,.62)),.75);
    let q=(s-out*.42)*19.+.5*step(0.,x);
    let j=floor(q);
    let tip=out/max(long,.001);
    let teeth=.09*abs(fract(out*62.)-.5);
    let wide=.46*pow(max(1.-tip,0.),.55)-teeth;
    let on=min(min((wide-abs(fract(q)-.5))/19.,s-.10),(.93+.12*leaf_hash(vec2(j+40.*step(0.,x),key))-tip)*long);
    let vein=smoothstep(0.,.10,abs(fract(q)-.5));
    return Twig(max(stalk,on),step(on,stalk)*.6,(.35+.45*leaf_hash(vec2(j,key+3.)))*(.6+.4*vein));
}
// How far a shoot goes that leaves the stem so far from its foot.
fn shoot_length(start:f32,wide:f32,top:f32)->f32{
    let k=clamp(start/3.2,0.,1.);
    return wide*pow(max(sin(3.1416*pow(k*.90+.07,top)),0.),.7);
}
// Shoots leave the stem to both sides in turn, and leaves leave a shoot the same
// way. The habit: how far shoots stand apart, and leaves on a shoot, how long a
// leaf is, and half its width as a share of that.
fn leafy(across_:f32,along_:f32,key:f32,habit:vec4<f32>,lobes:f32)->Twig{
    // No twig is straight, and no two shoots run side by side for long.
    let at=vec2(across_,along_);
    let sway=vec2(leaf_noise(at*1.3+key*5.),leaf_noise(at*1.3-key*3.))-.5;
    let across=across_+.34*sway.x*min(along_,1.);
    let along=along_+.42*sway.y;
    let bent=across+.05*sin(along*3.1+key)*min(along,1.);
    let side=step(0.,bent);
    let out=abs(bent);
    let stem=min(.020-.0055*along-out,3.05-along);
    let foot=(along-out*.9)/habit.x+.5*side;
    let i=floor(foot);
    let shoot=vec2(i*2.+side,key);
    let start=(i-.5*side+.5)*habit.x;
    let t=out*1.345;
    let long=min(shoot_length(start,1.62,.75)*(.45+.70*leaf_hash(shoot)),(3.16-start)*1.45);
    if start<.08 || t>long+habit.z*.7 {return Twig(stem,1.,.5);}
    let off=(fract(foot)-.5)*habit.x*.743;
    let twig=min(.0075*(1.2-t/max(long,.1))-abs(off),long-t);
    let j=t/habit.y+.5*step(0.,off);
    let id=vec2(floor(j)+40.*step(0.,off),shoot.x+shoot.y*17.3);
    let roll=leaf_hash(id);
    // The blade leaves its shoot at half a right angle.
    let turn=.80+.5*(leaf_hash(id+7.)-.5);
    let way=vec2(cos(turn),sin(turn));
    let q=vec2((fract(j)-.5)*habit.y+.5*habit.y,abs(off));
    let size=habit.z*(1.+.32*leaf_hash(id+3.));
    let l=vec2(dot(q,way),q.y*way.x-q.x*way.y)/size;
    let x=clamp(l.x,0.,1.);
    let wide=habit.w*sin(3.1416*pow(x,.82))*(1.+lobes*sin(x*26.));
    let blade=select(min(wide-abs(l.y),min(l.x,1.-l.x))*size,-1.,roll<.07);
    let rib=1.-.30*smoothstep(.05,.01,abs(l.y));
    let wood=max(stem,twig);
    // Short shoots bear leaves only: without them they are too fine to be seen.
    if u.custom[0].x>.5 {return Twig(select(stem,wood,leaf_hash(shoot+31.)>.42),1.,.5);}
    return Twig(max(wood,blade),step(blade,wood),roll*rib);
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
    let twig=(t-beside*.75)/habit.y+.5*step(0.,off);
    let j=floor(twig);
    let id=vec2(j+40.*step(0.,off),shoot.x+shoot.y*17.3);
    let left=long-(j+.5)*habit.y;
    let reach=min(left*.55,habit.x*.62)*(.60+.55*leaf_hash(id));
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
    return Twig(max(wood,leaf),step(max(leaf,.0),wood),mix(leaf_hash(id+11.),one,.4)*(.55+.45*smoothstep(0.,thick,axis)));
}
fn spray(uv:vec2<f32>,fine:f32)->Twig{
    let number=floor(uv.x*.125+.5);
    let across=uv.x-8.*number;
    let key=number%64.;
    switch plant_kind(uv) {
        case 2: {return leafy(across,uv.y,key,vec4(.27,.095,.130,.29),.20);}
        case 3: {return leafy(across,uv.y,key,vec4(.23,.085,.092,.36),0.);}
        case 4: {return leafy(across,uv.y,key,vec4(.24,.040,.062,.24),0.);}
        case 5: {return leafy(across,uv.y,key,vec4(.42,.190,.250,.36),.22);}
        case 6: {return needled(across,uv.y,key,vec4(.42,.150,.105,.020),fine);}
        case 7: {return needled(across,uv.y,key,vec4(.27,.078,.034,.013),fine);}
        case 8: {return frond(uv);}
        default: {return leafy(across,uv.y,key,vec4(.30,.105,.128,.27),0.);}
    }
}
// A spray from afar: clusters of leaves of about the size of a cell, thinner at
// the outline. Returns how far inside of one, in cells, and a random number.
fn clusters(uv:vec2<f32>,cell:f32)->vec2<f32>{
    let number=floor(uv.x*.125+.5);
    let kind=plant_kind(uv);
    let across=uv.x-8.*number;
    let conifer=kind==6 || kind==7;
    // Those of a conifer lie along its shoots.
    var at=vec2(across+37.*(number%64.),uv.y);
    if conifer {at=vec2(at.x*.55,uv.y-abs(across)*.72);}
    at/=cell;
    let coarse=leaf_noise(at*.8);
    let one=.6*leaf_noise(at*2.1+17.)+.4*leaf_noise(at*4.7);
    let wide=select(shoot_length(uv.y,1.10,.78),shoot_length(uv.y,1.05,.60),conifer);
    let rim=smoothstep(.35,1.05,abs(across)/max(wide,.05));
    return vec2(.5*coarse+.5*one-.41-.40*rim,one);
}

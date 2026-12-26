// Leaves of an old tree, cut out of flat sprays (old_growth.rs). Their UV runs
// across the spray in metres, with 8 m more for each one, and along it from
// its foot. Wood has a negative length. The shadow pass cuts them the same
// way, so that the sun comes through between the leaves.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let breeze=u.custom[1];
    let phase=breeze.x+dot(p.xz,vec2(.31,-.19));
    let lever=clamp((p.y-3.)/9.,0.,1.);
    let gust=.56+.34*sin(phase)+.23*sin(phase*2.+p.y*.54);
    var shift=vec3(breeze.y,0.,breeze.z)*lever*lever*gust*.8;
    if uv.y>0. {
        let flutter=sin(phase*4.+p.x*2.7+p.z*1.8+p.y*2.4)*uv.y*.045*(.3+length(breeze.yz));
        shift+=vec3(-breeze.z*.3,1.,breeze.y*.3)*flutter;
    }
    return p+shift;
}
fn leaf_hash(p:vec2<f32>)->f32{
    var q=fract(p.xyx*vec3(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
// Whether a tuft of leaves casts a shadow. So many sprays lie over one another
// that the sun would find no way down past all of them.
fn sunny(uv:vec2<f32>)->f32{
    if uv.x< -4. {return 1.;}
    return step(.79,leaf_hash(floor(uv*vec2(1.4,1.25)+.5)+5.));
}
// The frond of a fern, a unit long: pairs of toothed leaflets on a stalk.
fn frond(uv:vec2<f32>)->vec3<f32>{
    let key=floor(uv.x*.125+.5);
    let s=uv.y;
    let x=(uv.x-8.*key+.10*sin(s*2.6+key)*s)*.21;
    let out=abs(x);
    let stalk=step(out,.0085-.006*s);
    let k=clamp((s-.10)/.90,0.,1.);
    let long=.20*pow(sin(3.1416*pow(k,.62)),.75);
    let q=(s-out*.42)*19.+.5*step(0.,x);
    let j=floor(q);
    let tip=out/max(long,.001);
    let teeth=.09*abs(fract(out*62.)-.5);
    let wide=.46*pow(max(1.-tip,0.),.55)-teeth;
    let on=step(abs(fract(q)-.5),wide)*step(.10,s)*step(tip,.93+.12*leaf_hash(vec2(j+40.*step(0.,x),key)));
    let vein=smoothstep(0.,.10,abs(fract(q)-.5));
    return vec3(max(stalk,on),stalk*(1.-on)*.6,(.35+.45*leaf_hash(vec2(j,key+3.)))*(.6+.4*vein));
}
// Shoots leave the stem to both sides in turn, and leaves leave a shoot the
// same way. Returns whether anything is here, whether it is wood, and a random
// number of the leaf with its midrib dark.
fn spray(uv:vec2<f32>)->vec3<f32>{
    if uv.x< -4. {return frond(uv);}
    let key=floor(uv.x*.125+.5);
    let along=uv.y;
    let bent=uv.x-8.*key+.05*sin(along*3.1+key)*min(along,1.);
    let side=step(0.,bent);
    let out=abs(bent);
    let stem=step(out,.020-.0055*along)*step(along,3.05);
    // Shoots stand .3 m apart, at 48 degrees to the stem.
    let foot=(along-out*.9)/.30+.5*side;
    let i=floor(foot);
    let shoot=vec2(i*2.+side,key);
    let start=(i-.5*side+.5)*.30;
    let t=out*1.345;
    let u_=clamp(start/3.2,0.,1.);
    let long=min(1.62*pow(sin(3.1416*pow(u_*.90+.07,.75)),.7)*(.72+.42*leaf_hash(shoot)),(3.16-start)*1.45);
    let off=(fract(foot)-.5)*.30*.743;
    if start<.08 || t>long {return vec3(stem,stem,.5);}
    let twig=step(abs(off),.0075*(1.2-t/max(long,.1)));
    let j=t/.105+.5*step(0.,off);
    let id=vec2(floor(j)+40.*step(0.,off),shoot.x+shoot.y*17.3);
    let roll=leaf_hash(id);
    // The blade leaves its shoot at half a right angle.
    let turn=.80+.5*(leaf_hash(id+7.)-.5);
    let way=vec2(cos(turn),sin(turn));
    let q=vec2((fract(j)-.5)*.105+.052,abs(off));
    let size=.128+.040*leaf_hash(id+3.);
    let l=vec2(dot(q,way),q.y*way.x-q.x*way.y)/size;
    let wide=.27*sin(3.1416*pow(clamp(l.x,0.,1.),.82));
    let blade=step(abs(l.y),wide)*step(0.,l.x)*step(l.x,1.)*step(.07,roll);
    let rib=1.-.30*smoothstep(.05,.01,abs(l.y));
    let wood=max(stem,twig*(1.-blade));
    return vec3(max(wood,blade),wood,roll*rib);
}

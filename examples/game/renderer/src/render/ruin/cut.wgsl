// Noise for all that is built of pieces.

// Three noises for the price of one, with lumps of that size (m). Its lattice
// stands aslant, so that no lump lines up with the sides of a piece.
const ASLANT=mat3x3<f32>(.36,.48,-.80,-.80,.60,0.,.48,.64,.60);
fn grains(q:vec3<f32>,size:f32)->vec3<f32>{
    let p=ASLANT*q/size;
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    let at=vec2(0.,1.);
    let low=mix(mix(roll(i),roll(i+at.yxx),h.x),mix(roll(i+at.xxy),roll(i+at.yxy),h.x),h.z);
    let high=mix(mix(roll(i+at.xyx),roll(i+at.yyx),h.x),mix(roll(i+at.xyy),roll(i+at.yyy),h.x),h.z);
    return mix(low,high,h.y);
}
fn roll(i:vec3<f32>)->vec3<f32>{
    var a=fract(i*vec3(.1031,.1030,.0973)+vec3(.31,.17,.71));
    a+=dot(a,a.yxz+33.33);
    return fract((a.xxy+a.yxx)*a.zyx);
}
// Points strewn about, one to each cube of that size: how far the closest one
// is (m), and three numbers of its own.
fn strewn(q:vec3<f32>,size:f32)->vec4<f32>{
    let p=ASLANT*q/size;
    let base=floor(p-.5);
    var near=vec4(9.);
    for(var k=0;k<8;k++){
        let i=base+vec3(f32(k&1),f32((k>>1)&1),f32(k>>2));
        let r=roll(i);
        let far=length(p-i-.2-.6*r);
        if far<near.x {near=vec4(far,r);}
    }
    return near*vec4(size,1.,1.,1.);
}
// What a blow leaves where it takes something off that is hard: one flat scar beside
// the other, of about that size (m), and a ridge where two meet.
struct Scar {
    // How far it stands out (m), and how it leans.
    relief:f32,
    tilt:vec3<f32>,
    // How close to a ridge it is, and a number of the scar (0 to 1).
    ridge:f32,
    tone:f32,
};
fn scars(c:Cut,q:vec3<f32>,size:f32)->Scar{
    let share=fine(c,.5*size);
    if share<=0. {return Scar(0.,vec3(0.),.5,.5);}
    let scar=strewn(q,size);
    let far=scar.x/size;
    return Scar(.14*size*far*far*share,(scar.yzw-.5)*share,mix(.5,smoothstep(.25,.75,far),share),mix(.5,scar.y,share));
}
// What embers shine: a dull red, orange, and yellow where it is 1.
fn smoulders(heat:f32)->vec3<f32>{
    let t=clamp(heat,0.,1.2);
    return vec3(3.4,1.25*t*t,.26*t*t*t*t)*t*t*t;
}
// What cracked into lumps of about 1, in an upright lattice: how far the closest
// crack is, and three numbers of the lump. The second closest point can lie on
// either side of the cube that p is in.
fn cracked(p:vec3<f32>)->vec4<f32>{
    let base=floor(p)-1.;
    var one=vec4(9.); var two=vec4(9.); var own=vec3(0.);
    for(var k=0;k<27;k++){
        let i=base+vec3(f32(k%3),f32((k/3)%3),f32(k/9));
        let r=roll(i);
        let to=p-i-.25-.5*r;
        let far=dot(to,to);
        if far<one.w {two=one; one=vec4(to,far); own=r;} else if far<two.w {two=vec4(to,far);}
    }
    return vec4(.5*(two.w-one.w)/max(length(two.xyz-one.xyz),.01),own);
}

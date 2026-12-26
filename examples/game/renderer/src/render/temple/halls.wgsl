// The temple below the portals, as one distance function. Space repeats every
// 40 m, and the same cut is made again at a third of the size, four times
// over. Positions are in tens of metres from the middle of a crossing, with
// the axes of a room: Y up, Z where the room has its Y.
const FLOOR=-.2222;
const TOP=.6667;
const HAZE=vec3<f32>(.030,.055,.085);

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn hash3(p:vec3<f32>)->f32{
    var q=fract(p*.1031);
    q+=dot(q,q.zyx+31.32);
    return fract((q.x+q.y)*q.z);
}
fn noise3(p:vec3<f32>)->f32{
    let i=floor(p);
    let f=fract(p);
    let w=f*f*(3.-2.*f);
    let e=vec2(0.,1.);
    return mix(
        mix(mix(hash3(i),hash3(i+e.yxx),w.x),mix(hash3(i+e.xyx),hash3(i+e.yyx),w.x),w.y),
        mix(mix(hash3(i+e.xxy),hash3(i+e.yxy),w.x),mix(hash3(i+e.xyy),hash3(i+e.yyy),w.x),w.y),w.z);
}
fn fbm3(p:vec3<f32>,octaves:i32)->f32{
    var q=p;
    var sum=0.;
    var amp=.5;
    for(var i=0;i<octaves;i++){
        sum+=amp*noise3(q);
        q=q.yzx*2.03+17.3;
        amp*=.5;
    }
    return sum;
}

// Distance to the stone, and closeness to a carved rim.
fn carve(q:vec3<f32>)->vec2<f32>{
    let p=q-4.*round(q/4.);
    let cube=abs(p)-2.02;
    var d=max(cube.x,max(cube.y,cube.z));
    var rim=1e3;
    var s=.5;
    for(var i=0;i<4;i++){
        let a=p*s-2.*floor(p*s*.5)-1.;
        s*=3.;
        let r=abs(1.-3.*abs(a));
        let open=min(max(r.x,r.y),min(max(r.y,r.z),max(r.z,r.x)));
        let c=(open-1.)/s;
        // The last level is engraved rather than cut through.
        if i==3 {d=max(d,min(c,d+.010));} else {d=max(d,c);}
        if i==1 || i==2 {rim=min(rim,abs(c)*f32(3-i));}
    }
    return vec2(d,rim);
}
// Fluted columns down both sides of the halls, from the floor to the vault.
fn columns(q:vec3<f32>)->f32{
    let a=abs(q.xz-4.*round(q.xz/4.));
    let along=max(a.x,a.y);
    let p=vec2(min(a.x,a.y)-.5333,along-select(1.,1.6667,along>1.3333));
    let end=min(q.y-FLOOR,TOP-q.y);
    let flute=.006*abs(sin(atan2(p.y,p.x)*8.));
    let flare=.035*exp(-max(end,0.)*26.)+.020*smoothstep(.12,.10,end)+.012*smoothstep(.02,.0,abs(end-.16));
    return max((length(p)-.062-flare+flute*smoothstep(.12,.16,end))*.8,-end);
}
fn scene(p:vec3<f32>)->f32{return min(min(carve(p).x,columns(p)),p.y-FLOOR);}
fn slope(p:vec3<f32>,e:f32)->vec3<f32>{
    let k=vec2(1.,-1.)*e;
    return normalize(k.xyy*scene(p+k.xyy)+k.yyx*scene(p+k.yyx)+k.yxy*scene(p+k.yxy)+k.xxx*scene(p+k.xxx));
}
// How far a ray goes before it meets stone, or less than zero.
fn reach(eye:vec3<f32>,d:vec3<f32>,start:f32,far:f32,steps:i32)->f32{
    var t=start;
    for(var i=0;i<steps;i++){
        let h=scene(eye+d*t);
        if h<.0006*t+.0004 {return t;}
        t+=h*.88;
        if t>far {break;}
    }
    return -1.;
}
// A lamp hangs over every crossing, and halfway to the next.
fn lamp(p:vec3<f32>,halfway:bool)->vec3<f32>{
    let middle=4.*round(p/4.);
    let r=p-middle;
    let step=select(vec2(0.,sign(r.z)),vec2(sign(r.x),0.),abs(r.x)>abs(r.z))*2.;
    return middle+vec3(0.,.30,0.)+select(vec3(0.),vec3(step.x,0.,step.y),halfway);
}
// A carpet of squares within squares, each a third as wide: how gilded a place
// on the floor is, and how pale its stone.
fn inlay(p:vec2<f32>,blur:f32)->vec2<f32>{
    var gold=0.;
    var pale=.35;
    var s=.5;
    for(var i=0;i<4;i++){
        let a=p*s-2.*floor(p*s*.5)-1.;
        s*=3.;
        let r=abs(1.-3.*abs(a));
        let c=(min(r.x,r.y)-1.)/s;
        // Gilded lines around the wide squares, and stone of two shades within.
        let width=.0085/f32(1+i);
        if i<3 {gold=max(gold,(1.-smoothstep(width,width+blur,abs(c)))*(width/(width+blur*.5)));}
        pale=mix(pale,select(.15,.95,i%2==1),smoothstep(-blur,blur,c));
    }
    return vec2(gold,pale);
}

// `vein` moves the veins on with the room, so that no two rooms match and none
// ends at a seam.
fn lit(p:vec3<f32>,d:vec3<f32>,t:f32,vein_:vec2<f32>,full:bool)->vec3<f32>{
    let n=slope(p,.0011+.0004*t);
    let floor_=p.y<FLOOR+.004;
    let column=columns(p)<carve(p).x && !floor_;
    // Measured just inside the stone, where only a nearby opening is close.
    let rim=carve(p-n*.035).y;
    var ao=0.;
    for(var i=1;i<5;i++){
        let h=f32(i)*.06;
        ao+=(h-scene(p+n*h))*pow(.72,f32(i));
    }
    let open=clamp(1.-ao*3.6,0.,1.);
    let end=min(p.y-FLOOR,TOP-p.y);
    var gold=select(smoothstep(.015,.011,rim),smoothstep(.17,.165,end)*smoothstep(.10,.105,end)+smoothstep(.03,.025,end),column);
    var pale=0.;
    if floor_ {
        let pattern=inlay(p.xz,.0004+.0011*t/max(-d.y,.08));
        gold=pattern.x;
        pale=pattern.y;
    }
    // Veins run one way through the block, bent by slow turbulence.
    let q=p+vec3(vein_.x,0.,vein_.y);
    let flow=dot(q,vec3(2.2,1.7,1.2))+fbm3(q*1.9,4)*5.;
    let vein=pow(1.-abs(sin(flow)),16.)*smoothstep(.22,.55,noise3(q*1.6))
        +.5*pow(1.-abs(sin(flow*2.7+fbm3(q*4.6,3)*5.)),20.)*smoothstep(.3,.6,noise3(q*2.3+9.));
    let ground=mix(vec3(.040,.056,.072),vec3(.215,.235,.235),pale);
    let marble=mix(ground,vec3(.58,.60,.56),clamp(vein*.9,0.,1.))+.03*noise3(q*30.);
    let albedo=mix(marble,vec3(.95,.62,.24),gold);
    // Cold light from the open halls to the sides, warm light from the lamps.
    var c=albedo*vec3(.17,.42,.62)*open*open*(.35+.65*abs(n.x)+.3*n.y);
    for(var k=0;k<2;k++){
        let to=lamp(p,k==1)-p;
        let l=normalize(to);
        var shade=1.;
        if full {
            var s=.015;
            for(var i=0;i<16;i++){
                let h=scene(p+n*.003+l*s);
                shade=min(shade,12.*h/s);
                s+=clamp(h,.018,.25);
                if h<.0004 || s>length(to) {break;}
            }
            shade=clamp(shade,0.,1.);
        }
        let fall=1.25/(.14+dot(to,to));
        let spec=pow(max(dot(reflect(d,n),l),0.),mix(30.,46.,gold))*mix(.5,2.6,gold);
        c+=(albedo*max(dot(n,l),0.)*1.05+mix(vec3(1.),vec3(1.,.72,.35),gold)*spec)*vec3(1.,.66,.36)*shade*fall;
    }
    return c;
}
fn hazed(c:vec3<f32>,t:f32)->vec3<f32>{return mix(HAZE,c,exp(-t*t*.036));}

// What a ray sees that sets out from `p`, `t` from the eye.
fn temple(p:vec3<f32>,d:vec3<f32>,t:f32,vein:vec2<f32>,contact:f32)->vec3<f32>{
    let on=reach(p,d,0.,12.,90);
    if on<0. {return HAZE;}
    let hit=p+d*on;
    let far=t+on;
    var c=lit(hit,d,far,vein,far<4.5);
    if hit.y<FLOOR+.004 {
        c*=contact;
        // A polished floor, worn dull in patches.
        let gloss=(.12+.75*pow(1.+d.y,3.))*smoothstep(5.,2.5,far);
        if gloss>.02 {
            let grain=vec2(noise3(hit*40.),noise3(hit.zyx*40.+7.))-.5;
            let r=normalize(vec3(d.x,-d.y,d.z)+vec3(grain.x,0.,grain.y)*.02);
            let s=reach(hit+vec3(0.,.004,0.),r,.01,7.,40);
            var seen=HAZE;
            if s>0. {seen=hazed(lit(hit+r*s,r,far+s,vein,false),s*1.4);}
            c=mix(c,seen*mix(.5,1.,contact),gloss);
        }
    }
    return hazed(c,far);
}

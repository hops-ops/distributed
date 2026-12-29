// What feet leave in loose ground. A print is as deep as the foot sank in, the tread of a
// boot stands at the bottom of it, and what it pushed aside lies around it. The eye looks
// down into it. After an idea of GroundsJS, https://github.com/maxliebscher/GroundsJS
struct Tread {
    slope:vec2<f32>, // of the ground there, along XZ
    deep:f32,        // how far down, up to 1
    shade:f32,       // how much of the sun its edge keeps from there
    turned:f32,      // how much of the ground there is no longer as it lay
};
// How far from the edge of a foot, inside below 0. In lengths of the foot: Y runs toward
// the toes, X away from the other foot. Kinds are those of tracks.rs.
fn foot_edge(q:vec2<f32>,kind:i32)->f32{
    if kind<2 {
        let arch=exp(-pow((q.y+.09)/.12,2.));
        let half_=mix(.135,.178,smoothstep(-.14,.14,q.y))-.034*arch;
        return length(vec2(q.x-.030*arch,q.y-clamp(q.y,-.36,.32)))-half_;
    }
    if kind==2 {
        // Cloven hoof. Leave an unbroken ridge between the two toes.
        return length(q-vec2(select(-.18,.18,q.x>0.),clamp(q.y,-.24,.22)))-.131;
    }
    // Central pad and a curved row of four toes.
    var edge=length(q+vec2(0.,.156))-.242;
    for(var toe=0;toe<4;toe++) {
        let x=(f32(toe)-1.5)*.222;
        edge=min(edge,length(q-vec2(x,.295-1.39*x*x))-.096);
    }
    return edge;
}
// The height there, from -1 at the bottom. Wind rounds an old print off.
fn dent(q:vec2<f32>,kind:i32,worn:f32,grit:f32,fine:f32)->f32{
    let edge=foot_edge(q,kind)+.045*(grit-.5);
    let wall=mix(.034,.13,worn);
    var bed=1.-smoothstep(-wall,.35*wall,edge);
    if kind==0 && fine>0. {
        let pads=1.-smoothstep(-.21,-.16,q.y)*(1.-smoothstep(-.07,-.02,q.y));
        let rows=smoothstep(-.15,.45,cos(74.*(q.y+.32*abs(q.x))));
        bed*=1.-.34*fine*(1.-worn)*pads*rows*(1.-smoothstep(-.050,-.026,edge));
    }
    let off=(edge-.050-.03*worn)/mix(.034,.06,worn);
    return (.10+.75*grit)*(1.-.6*worn)*exp(-off*off)-bed;
}
// `look` runs from the eye to the ground at `p`, `depth` is how far a boot sinks in (m),
// `grit` how it crumbles there, and `fine` whether its tread is wider than the pixels.
fn tread(p:vec2<f32>,look:vec3<f32>,depth:f32,grit:f32,fine:f32)->Tread{
    var none=Tread(vec2(0.),0.,0.,0.);
    var near=1.e9; var print=vec4(0.); var q=vec2(0.);
    for(var i=0;i<PRINTS;i++){
        let one=climate.prints[i];
        if one.w==0. {break;}
        let size=.01*(floor(abs(one.w))%100.);
        let d=p-one.xy;
        if dot(d,d)>.5*size*size {continue;}
        let way=vec2(cos(one.z),sin(one.z));
        let to=vec2(sign(one.w)*dot(d,vec2(-way.y,way.x)),dot(d,way))/size;
        let edge=size*foot_edge(to,i32(abs(one.w)*.01));
        // The newer one of two in the same place counts.
        if edge<=near {near=edge;print=one;q=to;}
    }
    if near>1. {return none;}
    let kind=i32(abs(print.w)*.01);
    let size=.01*(floor(abs(print.w))%100.);
    let fresh=fract(abs(print.w));
    let worn=1.-fresh;
    let sunk=depth*clamp(size/.36,.4,1.7)*smoothstep(0.,.3,fresh);
    let way=vec2(cos(print.z),sin(print.z));
    let across=sign(print.w)*vec2(-way.y,way.x);
    let scale=sunk/size;
    // Down along the look until it meets the ground, from above the highest rim of `dent`.
    const HIGH=.86; const STEPS=16;
    let pace=(1.+HIGH)/f32(STEPS);
    let shift=vec2(dot(look.xz,across),dot(look.xz,way))*scale/max(-look.y,.22*length(look));
    var z=HIGH; var at=q-shift*HIGH; var over=z-dent(at,kind,worn,grit,fine);
    for(var i=0;i<STEPS;i++){
        let to=at+shift*pace;
        let gap=z-pace-dent(to,kind,worn,grit,fine);
        if gap<=0. {
            let t=over/max(over-gap,1.e-4);
            at+=shift*pace*t; z-=pace*t;
            break;
        }
        at=to; z-=pace; over=gap;
    }
    const E=.012;
    let slope=scale/(2.*E)*vec2(
        dent(at+vec2(E,0.),kind,worn,grit,fine)-dent(at-vec2(E,0.),kind,worn,grit,fine),
        dent(at+vec2(0.,E),kind,worn,grit,fine)-dent(at-vec2(0.,E),kind,worn,grit,fine));
    var shade=0.;
    let sun=climate.sun.xyz;
    if sun.y>.02 {
        let ray=vec2(dot(sun.xz,across),dot(sun.xz,way))*scale/max(sun.y,.10);
        for(var i=1;i<=6;i++){
            let up=(HIGH-z)*f32(i)/6.;
            shade=max(shade,smoothstep(.0,.14,dent(at+ray*up,kind,worn,grit,fine)-z-up));
        }
    }
    let held=smoothstep(0.,.3,fresh);
    return Tread(slope.x*across+slope.y*way,clamp(-z,0.,1.)*held,shade*held,
        held*(1.-smoothstep(.06,.15,foot_edge(at,kind))));
}

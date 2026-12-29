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
        // Each hoof wall makes a broad heel and a tapered tip. The
        // raised ridge of sand starts thin, opening toward the toes.
        let fore=smoothstep(.0,.43,q.y);
        let axis=.139-.009*fore;
        let end=.815*(q.y-clamp(q.y,-.207,.29));
        let x=abs(q.x);
        let heel=smoothstep(.15,.362,-q.y);
        let wall=length(vec2(x-axis,end))-.154+.046*fore+.021*heel;
        let hollow=.028*heel*(1.-smoothstep(0.,.102,abs(x-.119)));
        return max(wall+hollow,.007+.046*fore-x);
    }
    // Sample both pairs in eighths of a model metre. The cat's
    // 8 cm print spans .08/.61 model metres, the dog's .13/1.04.
    // Track centres are 14 model mm ahead of the ankle. Hind paws
    // are 90% as wide and the cat's pads are 87% as long.
    let cat=kind==4 || kind==6;
    let p=q*select(1.,.64/.61,cat);
    let lateral=p.x*select(1.,1./.90,kind>=5);
    let x=abs(lateral);
    let y=(p.y+.112)*select(1.,1./.87,cat);
    // The inside toes lead by a few millimetres on each foot. Mirror
    // the pair before measuring either ellipse, including in the gap.
    let lead=y+.111*lateral;
    let inside=vec2(x-.092,.58*(lead-.417));
    let outside=vec2(x-.276,.58*(lead-.285));
    let toes=sqrt(min(dot(inside,inside),dot(outside,outside)))-.070;
    let arch=select(x,abs(x-.088),cat);
    let notch=.036*(1.-smoothstep(0.,.111,arch))*smoothstep(.067,.18,-y);
    let heel=length(vec2(x*(1.+1.15*y),1.14*(y+.024-notch)))-.227;
    let paw=min(toes,heel);
    if cat {return paw;}
    // Only a dog leaves the ends of the claws just ahead of the pads.
    let tips=vec2(x-.102,.78*(lead-.704));
    let claws=vec2(x-.309,.78*(lead-.558));
    let nails=sqrt(min(dot(tips,tips),dot(claws,claws)))-.016;
    return min(paw,nails);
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
fn tread(p:vec2<f32>,look:vec3<f32>,normal:vec3<f32>,depth:f32,grit:f32,fine:f32)->Tread{
    let none=Tread(vec2(0.),0.,0.,0.);
    if climate.prints[0].w==0. {return none;}
    // Invert the tilt in paw() to measure distances along the ground.
    // For a unit normal n, d + bank*dot(bank,d) lifts a horizontal
    // offset into the tangent plane. Limit the grade to .87 as in Plane.
    let n=normalize(normal);
    let stretch=max(.001,max(n.y*(1.+n.y),3.07*dot(n.xz,n.xz)));
    let bank=n.xz*inverseSqrt(stretch);
    var near=1.e9; var print=vec4(0.); var q=vec2(0.);
    for(var i=0;i<PRINTS;i++){
        let one=climate.prints[i];
        if one.w==0. {break;}
        let size=.01*(floor(abs(one.w))%100.);
        let d=p-one.xy;
        if dot(d,d)>.5*size*size {continue;}
        let way=vec2(cos(one.z),sin(one.z));
        let kind=i32(abs(one.w)*.01);
        var offset=d;
        if kind>=2 {
            // Rotate around the ankle. The print's centre follows it
            // forward by 14 mm multiplied by the breed scale.
            let animal=select(select(1.04,.61,kind==4 || kind==6),1.11,kind==2);
            offset+=bank*dot(bank,d+.014*animal*way);
        }
        let to=vec2(sign(one.w)*dot(offset,vec2(-way.y,way.x)),dot(offset,way))/size;
        let edge=size*foot_edge(to,kind);
        // The newer one of two in the same place counts.
        if edge<=near {near=edge;print=one;q=to;}
    }
    if near>1. {return none;}
    let kind=i32(abs(print.w)*.01);
    let size=.01*(floor(abs(print.w))%100.);
    let fresh=fract(abs(print.w));
    let worn=1.-fresh;
    // A small paw depresses less powder than a boot. Keep the same
    // ratio of depth to length down to the size of a cat's footprint.
    let sunk=depth*clamp(size/.36,.2,1.7)*smoothstep(0.,.3,fresh);
    var way=vec2(cos(print.z),sin(print.z));
    var across=sign(print.w)*vec2(-way.y,way.x);
    var incline=vec2(0.);
    if kind>=2 {
        // Use the same basis for parallax, rim lighting and penumbra.
        way+=bank*dot(bank,way);
        across+=bank*dot(bank,across);
        incline=n.xz/max(n.y,.754);
    }
    let scale=sunk/size;
    // Down along the look until it meets the ground, from above the highest rim of `dent`.
    const HIGH=.86; const STEPS=16;
    let pace=(1.+HIGH)/f32(STEPS);
    let shift=vec2(dot(look.xz,across),dot(look.xz,way))*scale/max(-look.y-dot(look.xz,incline),.22*length(look));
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
    let elevation=sun.y+dot(sun.xz,incline);
    if elevation>.02 {
        let ray=vec2(dot(sun.xz,across),dot(sun.xz,way))*scale/max(elevation,.10);
        for(var i=1;i<=6;i++){
            let up=(HIGH-z)*f32(i)/6.;
            shade=max(shade,smoothstep(.0,.14,dent(at+ray*up,kind,worn,grit,fine)-z-up));
        }
    }
    let held=smoothstep(0.,.3,fresh);
    return Tread(slope.x*across+slope.y*way,clamp(-z,0.,1.)*held,shade*held,
        held*(1.-smoothstep(.06,.15,foot_edge(at,kind))));
}

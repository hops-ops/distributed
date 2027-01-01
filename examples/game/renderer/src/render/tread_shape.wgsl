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

// tracks.rs stores the turn in the fractional part and the bed elevation
// in the integer part. A mark never projects onto a different storey.
fn print_height(mark:vec4<f32>)->f32{return (floor(mark.z)-1024.)*.125;}
fn print_heading(mark:vec4<f32>)->f32{return 6.28318530718*(fract(mark.z)-.05)/.90;}
fn print_kind(mark:vec4<f32>)->i32{return i32(abs(mark.w)*.01)%10;}
fn print_wet(mark:vec4<f32>)->bool{return abs(mark.w)>=1000.;}

// A shallow wet print on hard paving has no raised sand rim. The same
// inexpensive silhouette works on the software terrain material, too.
fn tread_mask(p:vec3<f32>,pixel:f32,hard:bool)->f32{
    if climate.prints[0].w==0. || pixel>.15 {return 0.;}
    var mark=0.;
    for(var i=0;i<PRINTS;i++){
        let one=climate.prints[i];
        if one.w==0. {break;}
        if hard && !print_wet(one) {continue;}
        let size=.01*(floor(abs(one.w))%100.);
        let d=p.xz-one.xy;
        if dot(d,d)>.55*size*size || abs(p.y-print_height(one))>.23 {continue;}
        let heading=print_heading(one);
        let way=vec2(cos(heading),sin(heading));
        let q=vec2(sign(one.w)*dot(d,vec2(-way.y,way.x)),dot(d,way))/size;
        let kind=print_kind(one);
        let aa=clamp(pixel/size,.015,.20);
        let fresh=smoothstep(0.,.45,fract(abs(one.w)));
        let edge=foot_edge(q,kind);
        var bed=1.-smoothstep(-aa,aa,edge);
        if kind==0 {
            // The heel and toe blocks leave less water between their ribs.
            let bridge=smoothstep(-.20,-.16,q.y)*(1.-smoothstep(-.06,-.02,q.y));
            let rows=smoothstep(-.25,.48,cos(74.*(q.y+.32*abs(q.x))));
            let detail=1.-smoothstep(.015,.07,pixel);
            bed*=1.-detail*(.75*bridge+.34*(1.-bridge)*rows);
        }
        mark=max(mark,bed*fresh*select(.70,1.,print_wet(one)));
    }
    return mark*(1.-smoothstep(.065,.15,pixel));
}

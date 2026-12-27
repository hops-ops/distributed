// Monsters: one program for a creature's hide, its horn, its eyes and its fur.
// u.custom[0] clock, hit flash, wind-up, kind (0 hide, 1 horn, 2 eye, 3 fur)
// u.custom[1] base RGB, pattern (0 stripes, 1 rosettes, 2 saddle, 3 plain)
// u.custom[2] belly RGB, coarseness of the fur
// u.custom[3] marking RGB, seed
// u.custom[4] eye glow RGB, where the nose is along the rest body
// u.custom[5] length of the fur (m), how many shells it is drawn in
// The fur is the hide drawn again in shells, each an instance a little further
// out along the normal, cut down to the strands that reach that far.
// The hide's colour attribute is not a colour: it is where the fragment is on
// the rest body, so the coat is painted per pixel and moves with the skin.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if u.custom[0].w<2.5 {return p;}
    let h=(f32(vertex_instance_index)+1.)/u.custom[5].y;
    // Short on the legs and the muzzle, long over the back; it lies back
    // and hangs.
    let reach=u.custom[5].x*(1.-.8*clamp(uv.y,0.,1.))*(.7+.6*max(uv.x,0.));
    return p+(n*h+vec3(-.4,-.45,0.)*h*h)*reach;
}

fn hide_hash(p:vec3<f32>)->f32{
    var q=fract(p*vec3(.1031,.1030,.0973));
    q+=dot(q,q.yxz+33.33);
    return fract((q.x+q.y)*q.z);
}
fn hide_noise(p:vec3<f32>)->f32{
    let i=floor(p);
    let f=fract(p);
    let w=f*f*(3.-2.*f);
    return mix(
        mix(mix(hide_hash(i),hide_hash(i+vec3(1.,0.,0.)),w.x),
            mix(hide_hash(i+vec3(0.,1.,0.)),hide_hash(i+vec3(1.,1.,0.)),w.x),w.y),
        mix(mix(hide_hash(i+vec3(0.,0.,1.)),hide_hash(i+vec3(1.,0.,1.)),w.x),
            mix(hide_hash(i+vec3(0.,1.,1.)),hide_hash(i+vec3(1.,1.,1.)),w.x),w.y),
        w.z);
}
fn hide_fbm(p:vec3<f32>)->f32{
    return hide_noise(p)*.55+hide_noise(p*2.07+7.3)*.3+hide_noise(p*4.3+3.1)*.15;
}
// Where a fragment is on the rest body, in metres.
fn hide_rest(s:VertexOut)->vec3<f32>{return (s.color.rgb-.5)*4.;}
fn hide_nose(s:VertexOut)->f32{
    let x=hide_rest(s).x;
    return smoothstep(u.custom[4].w-.016,u.custom[4].w+.014,x)*smoothstep(-.5,.1,s.uv.x)*clamp(s.uv1.y,0.,1.);
}
// Strands of fur, 0 to 1: they lie along the body and run down the legs. An
// octave too fine for the pixel fades out before it can shimmer.
fn hide_strands(s:VertexOut)->f32{
    let q=hide_rest(s)+u.custom[3].w;
    let pixel=length(fwidth(q));
    let coarse=1.-smoothstep(.35,1.1,pixel*150.);
    let fine=1.-smoothstep(.35,1.1,pixel*330.);
    // Locks of the coat, which stay in view from across the arena.
    let along=hide_noise(q*vec3(7.,44.,44.))*.4
        +mix(.5,hide_noise(q*vec3(20.,150.,150.)),coarse)*.36
        +mix(.5,hide_noise(q*vec3(48.,330.,330.)),fine)*.24;
    let down=hide_noise(q*vec3(44.,7.,44.))*.4
        +mix(.5,hide_noise(q*vec3(150.,20.,150.)),coarse)*.36
        +mix(.5,hide_noise(q*vec3(330.,48.,330.)),fine)*.24;
    return mix(down,along,clamp(s.uv1.y,0.,1.));
}
// Whether a lock of fur stands here at height h, and its tone. The locks are
// 1/f metres apart, scattered, each with a length of its own and tapering to
// its tip; two layers of them overlap so that no row shows.
fn hide_lock(q:vec3<f32>,h:f32,f:vec3<f32>)->vec2<f32>{
    var found=vec2(0.);
    for(var layer=0;layer<2;layer++) {
        let cell=q*f+f32(layer)*vec3(.5,.37,.61);
        let id=floor(cell)+f32(layer)*19.;
        let roll=vec3(hide_hash(id),hide_hash(id+17.3),hide_hash(id+41.7));
        let reach=.35+.65*roll.x;
        let d=fract(cell)-.5-(roll.yzx-.5)*.56;
        if h<=reach && length(d)<.58*(1.-.8*h/reach) {found=vec2(1.,roll.z);}
    }
    return found;
}
// How coarsely the fur is seen: 0 strand by strand, 1 in locks, 2 as a pelt.
fn hide_far(s:VertexOut)->f32{
    let pixel=length(fwidth(hide_rest(s)));
    return smoothstep(.45,1.1,pixel*230.)+smoothstep(.5,1.2,pixel*84.);
}
fn hide_coat(s:VertexOut)->vec3<f32>{
    let p=hide_rest(s);
    let q=p+u.custom[3].w;
    let up=s.uv.x;
    let out=clamp(s.uv.y,0.,1.);
    let mouth=clamp(s.uv1.x,0.,1.);
    let trunk=clamp(s.uv1.y,0.,1.);
    let under=smoothstep(.15,.8,-up);
    let warp=hide_fbm(q*2.6);
    let flank=(1.-under)*smoothstep(-.45,.1,up);
    let pattern=u.custom[1].w;
    var mark=0.;
    if pattern<.5 {
        // Stripes: broad over the back, tapering to nothing on the belly,
        // and bands around the legs.
        let body=sin(p.x*36.+warp*11.+p.y*7.);
        let legs=sin(p.y*46.+warp*7.+p.x*8.);
        let edge=mix(.97,.3,smoothstep(-.7,.8,up));
        let ragged=(hide_noise(q*vec3(9.,30.,9.))-.5)*.5;
        mark=smoothstep(edge,edge+.14,mix(legs,body,trunk)+ragged)*mix(1.,flank,trunk);
    } else if pattern<1.5 {
        // Rosettes: a dark ring around a duller middle.
        let cell=hide_fbm(q*17.);
        let ring=smoothstep(.53,.57,cell)*(1.-smoothstep(.61,.65,cell));
        mark=(ring+.35*smoothstep(.63,.7,cell))*mix(.6,flank,trunk);
    } else if pattern<2.5 {
        // A dark saddle that breaks up down the flanks.
        mark=smoothstep(-.25,.55,up+(warp-.5)*.9)*mix(.3,.9,trunk);
    }
    var c=mix(u.custom[1].rgb,u.custom[3].rgb,mark*.8);
    c=mix(c,u.custom[2].rgb,under*.82*trunk);
    c=mix(c,u.custom[3].rgb,smoothstep(.74,.98,up)*.45*trunk);
    c=mix(c,u.custom[3].rgb,out*.8);
    let patches=hide_fbm(q*5.)-.5;
    let strands=hide_strands(s)-.5;
    c*=1.+patches*.3+strands*(.3+.3*u.custom[2].w);
    c=mix(c,vec3(.022,.02,.02),hide_nose(s));
    // Dark lips, and the flesh behind them only a little red.
    let gums=vec3(.075,.022,.024)*(.7+.6*hide_noise(q*60.));
    c=mix(c,gums,mouth);
    return max(c,vec3(0.));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let kind=u.custom[0].w;
    if kind>2.5 {
        let h=(f32(s.instance_index)+1.)/u.custom[5].y;
        let q=hide_rest(s)+u.custom[3].w;
        let far=hide_far(s);
        let coat=hide_coat(s);
        // The coat lies back along the body and down the legs: a lock
        // leans that way as it rises, three times as long as it is wide.
        let trunk=s.uv1.y>.5;
        let lie=select(vec3(0.,1.,0.),vec3(.93,.37,0.),trunk);
        let grain=select(vec3(1.,.33,1.),vec3(.33,1.,1.),trunk);
        let root=q+lie*h*u.custom[5].x*1.6;
        var lock=vec2(0.);
        if far<1. {lock=hide_lock(root,h,grain*230.);}
        if far>0. {lock=mix(lock,hide_lock(root,h,grain*84.),clamp(far,0.,1.));}
        // No fur in the mouth or on the nose.
        let bare=step(.1,s.uv1.x)+step(.2,hide_nose(s));
        let alpha=mix(lock.x,step(h,.3),clamp(far-1.,0.,1.))*(1.-clamp(bare,0.,1.));
        // Dark between the roots, and the tips catch the light.
        return vec4(coat*mix(.5,1.2,h)*(.84+.32*lock.y),alpha);
    }
    if kind>1.5 {return vec4(u.custom[4].rgb,1.);}
    if kind>.5 {return vec4(s.color.rgb,1.);}
    // The skin under the coat is in its shade.
    return vec4(hide_coat(s)*mix(.6,1.,clamp(hide_far(s)-1.,0.,1.)*(1.-s.uv1.x)+s.uv1.x),1.);
}

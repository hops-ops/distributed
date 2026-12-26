// Marble of columns, and slabs of granite that were sawn and polished.
fn polished(c:Cut,kind:i32)->Finish{
    let q=c.own;
    if kind==7 {
        var color=vec3(0.);
        let gloss=granite_crystals(q*1.6,c.away*1.6,&color);
        color=mix(color*vec3(.62,.60,.60),vec3(.44,.42,.40)*(.7+.6*stone_noise(q,1800.)),c.fresh);
        return Finish(color,.004*c.fresh*stone_noise(q,900.),vec3(0.),mix(.10,.85,c.fresh),0.);
    }
    let warp=vec3(stone_noise(q,70.),stone_noise(q+7.,70.),stone_noise(q+13.,70.))-.5;
    let p=q+.55*warp;
    let vein=abs(stone_noise(p,150.)-.5)*2.;
    let thin=abs(stone_noise(p*vec3(1.,.5,1.)+3.,420.)-.5)*2.;
    let cloud=stone_noise(q,45.);
    var color=mix(vec3(.700,.690,.665),vec3(.800,.790,.765),cloud);
    color=mix(color,vec3(.430,.440,.450),.62*(1.-smoothstep(.0,.10,vein))*smoothstep(.35,.65,cloud));
    color=mix(color,vec3(.560,.555,.545),.35*(1.-smoothstep(.0,.08,thin)));
    // Rain took its polish.
    let worn=1.-c.inside;
    let sugar=stone_noise(q,2600.);
    color*=1.-.10*worn*stone_noise(q*vec3(1.,1.,1.),240.);
    let seam=joint(c,.0025)*(1.-c.fresh);
    color*=1.-.55*seam;
    color=mix(color,vec3(.790,.785,.770)*(.86+.24*sugar),c.fresh);
    let relief=-.006*seam+.0012*sugar*worn+c.fresh*(.014*stone_noise(q,500.)+.006*sugar);
    return Finish(color,relief,vec3(0.),mix(mix(.34,.62,worn),.80,c.fresh),0.);
}

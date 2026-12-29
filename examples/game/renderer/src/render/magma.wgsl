// The CPU field defines the meandering channel and its cooling cap. Fractured
// basalt islands travel along that channel, exposing hot seams at their edges.
@group(1) @binding(2) var<storage,read> lava_field:array<u32>;
fn magma_cell(i:vec2<i32>)->vec4<f32>{
    let q=clamp(i,vec2(0),MAGMA_SIZE-vec2(1));
    return unpack4x8unorm(lava_field[u32(q.x+q.y*MAGMA_SIZE.x)]);
}
fn magma_sample(uv:vec2<f32>)->vec4<f32>{
    let p=clamp(uv,vec2(0.),vec2(1.))*vec2<f32>(MAGMA_SIZE-vec2(1));
    let i=vec2<i32>(floor(p));
    let f=fract(p);
    return mix(mix(magma_cell(i),magma_cell(i+vec2(1,0)),f.x),
        mix(magma_cell(i+vec2(0,1)),magma_cell(i+vec2(1,1)),f.x),f.y);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let cap=magma_sample(uv);
    let crest=sin(uv.y*46.-cut_flow()*3.+uv.x*4.8);
    let liquid=clamp(cap.y+u.custom[1].y-molten.state.y,0.,1.);
    return p+vec3(0.,MAGMA_RELIEF*(.65*cap.z+.35*crest)*liquid,0.);
}
// Gap between two closest random sites. A dark plate owns every Voronoi
// interior; the hottest fluid occupies its torn, irregular boundary.
fn magma_fracture(p:vec2<f32>)->vec2<f32>{
    let tile=floor(p);
    let local=fract(p);
    var near=12.;
    var next=12.;
    var plate=0.;
    for(var y=-1; y<=1; y++){
        for(var x=-1; x<=1; x++){
            let delta=vec2(f32(x),f32(y));
            let h=magma_hash(tile+delta);
            let v=delta+.17+.66*h-local;
            let d=dot(v,v);
            if d<near { next=near; near=d; plate=h.x; }
            else { next=min(next,d); }
        }
    }
    return vec2(max(0.,next-near),plate);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let q=magma_sample(s.uv);
    let bank=smoothstep(.10,.78,q.x);
    let liquid=clamp(q.y+u.custom[1].y-molten.state.y,0.,1.);
    let cap=clamp(q.z+u.custom[1].z-molten.state.z,0.,1.);
    let heat=clamp(q.w+u.custom[2].z-molten.cool.w,0.,1.);
    let seed=u.custom[0].z;
    let metres=s.uv*u.custom[0].xy;
    let flow=cut_flow();
    // Bound the eddies along the banks. Accumulating a different phase
    // per texel would stretch the crust into streaks after a long session.
    let drag=(.5-bank)*.42*sin(flow*.64+metres.y*.86+seed);
    let p=vec2(metres.x,metres.y-flow*.64+drag);
    let warped=p+vec2(magma_noise(p*.81+seed),magma_noise(p.yx*.56+seed))*.42;
    let seams=magma_fracture(warped*vec2(2.35,1.43)+seed);
    let fine=magma_fracture(warped*vec2(5.10,3.74)+seed*.38);
    let grain=magma_noise(p*16.+seed);
    let width=mix(.018,.115,liquid)*mix(.68,1.2,1.-cap);
    let aa=max(.006,fwidth(seams.x)*.66);
    let cracks=1.-smoothstep(width,width+.045+aa,seams.x);
    let fissures=(1.-smoothstep(.012,.075+fwidth(fine.x),fine.x))*.42;
    let molten_river=smoothstep(.48,.96,bank)*(1.-smoothstep(.28,.83,cap))*.62;
    let exposed=clamp(max(cracks,molten_river)+fissures,0.,1.)*liquid;
    // Rough, cooler slabs remain legible even in daylight. Fine red cracks
    // have a hotter yellow core around the moving liquid pockets.
    let crust=mix(vec3(.135,.082,.064),molten.cool.xyz*.54,.24+.34*seams.y)
        *(.58+.82*grain)*(.65+.35*climate.sun.w);
    // Compress the incandescent core before display. Atmospheric exposure
    // otherwise pushes all three channels into white along the whole seam.
    let core=smoothstep(.25,.86,exposed)*smoothstep(.28,.83,heat)*(.55+.55*grain);
    let light=1.-exp(-molten.hot.xyz*u.custom[2].w*vec3(.30,.079,.012));
    let lava=mix(vec3(.82,.083,.004),light*vec3(.63,.51,.24)+vec3(.72,.30,.017),core)*mix(.78,1.18,grain);
    let radiance=smoothstep(.09,.65,exposed)*smoothstep(.28,.78,heat);
    let glow=u.custom[1].y*(.075+.13*grain+fissures*.34)*(.34+.66*heat);
    let warm=vec3(1.,.16,.028)*glow*(1.-radiance);
    return aired(vec4(mix(crust+warm,lava,radiance),1.),s);
}

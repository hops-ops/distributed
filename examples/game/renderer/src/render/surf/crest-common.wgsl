struct Crest {
    center:vec4<f32>, // shoreline anchor, half-width
    shore:vec4<f32>, // uphill direction, half-length, instantaneous height
    stage:vec4<f32>, // cross-shore travel, curl, foam, phase
    life:vec4<f32>, // opacity, seed, period, maximum height
    water:vec4<f32>, // periodic sea coordinate, phase slope, total travel
    bed:array<vec4<f32>,13>, // thirteen bathymetric transects at -5, -2, 0 and 2.2 m
};
@group(1) @binding(3) var<storage,read> crests:array<Crest>;

fn surf_hash(p:vec2<f32>)->f32{
    var q=fract(p.xyx*vec3(.1031,.1030,.0973));q+=dot(q,q.yzx+33.33);return fract((q.x+q.y)*q.z);
}
fn surf_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(mix(surf_hash(i),surf_hash(i+vec2(1.,0.)),h.x),mix(surf_hash(i+vec2(0.,1.)),surf_hash(i+vec2(1.)),h.x),h.y);
}
// Catmull-Rom through the control points in water::breaker. From 0.6
// to 0.7 the lip can turn back toward the hollow under the wave.
fn profile(u:f32,c:f32)->vec2<f32>{
    let control=array<vec2<f32>,11>(
        vec2(-1.,0.),vec2(-.67,.13),vec2(-.34,.56),vec2(-.10,.94),
        vec2(.12+.11*c,.93+.07*c),vec2(.19+.33*c,.72+.1*c),
        vec2(.27+.35*c,.50-.22*c),vec2(.39-.16*c,.25+.26*c),
        vec2(.56-.30*c,.095),vec2(.75,.02),vec2(1.,0.));
    let p=clamp(u,0.,1.)*10.;let i=min(9,i32(floor(p)));let t=p-f32(i);
    let a=control[max(0,i-1)];let b=control[i];let d=control[i+1];let e=control[min(10,i+2)];
    return .5*(2.*b+(-a+d)*t+(2.*a-5.*b+4.*d-e)*t*t+(-a+3.*b-3.*d+e)*t*t*t);
}
fn shore_bed(w:Crest,x:f32,z:f32)->f32{
    let f=clamp(x,0.,1.)*12.;
    let i=min(11u,u32(f));
    let h=mix(w.bed[i],w.bed[i+1u],f-f32(i));
    if z< -2. {return mix(h.x,h.y,max(0.,(z+5.)/3.));}
    if z<0. {return mix(h.y,h.z,(z+2.)*.5);}
    return mix(h.z,h.w,min(1.,z/2.2));
}
fn peel(w:Crest,along:f32)->f32{
    // The arriving swell reaches successive points along a slanted
    // shoreline at different times. Fine turbulence roughens the lip.
    return w.stage.w+w.water.z*along+.022*sin(5.4*along+SEA_TAU*w.life.y);
}
// A wave is highest in its middle and runs out to both ends.
fn crest_end(along:f32)->f32{return 1.-smoothstep(.25,1.,abs(along));}
fn crest_pos(w:Crest,uv:vec2<f32>)->vec3<f32>{
    let along=uv.x*2.-1.;
    let fade=crest_end(along);
    let cycle=peel(w,along);
    let seed=SEA_TAU*w.life.y;
    let lip=smoothstep(.31,.56,uv.y)*(1.-smoothstep(.58,.8,uv.y));
    let flow=surf_noise(vec2(along*12.1+seed,uv.y*3.-w.stage.w*4.))-.5;
    let curl=w.stage.y*fade*mix(.56,1.,smoothstep(.18,.58,cycle));
    let p=profile(uv.y,curl);
    let bend=.14*sin(along*3.7+seed)+.046*sin(along*10.5+seed+cycle*3.8);
    let cross=w.stage.x+w.water.z*along*w.water.w+(p.x+bend+.086*flow*lip)*w.center.w;
    let offset=w.shore.xy*cross+vec2(-w.shore.y,w.shore.x)*along*w.shore.z;
    let phase=w.water.xy+vec2(offset.x,-offset.y);
    let level=climate.ground.w+water_stage(phase/40.).x;
    let depth=level-shore_bed(w,uv.x,cross);
    let liquid=1.-shore_sample(phase/40.).w;
    let shoal=smoothstep(0.,.24,depth)*(.05+.95*liquid);
    // Sample the same three displacement bands at each vertex of the
    // turning sheet. The feet roll with both the heave and lateral drift.
    let wave=(sea_band(phase,0u).displacement.xyz+sea_band(phase,1u).displacement.xyz+
              sea_band(phase,2u).displacement.xyz*.4)*shoal;
    let grounding=smoothstep(0.,max(.10,w.shore.w*.86),depth)*liquid;
    let detail=.93+.11*sin(along*6.3+seed)+.057*sin(along*15.7+cycle*2.5)+.14*lip*flow;
    let tuck=mix(1.,1.-.67*lip,smoothstep(.69,.85,cycle));
    let rise=max(0.,p.y)*w.shore.w*fade*grounding*detail*tuck;
    let xz=w.center.xz+offset+vec2(wave.y,-wave.z)*.58;
    // Sink the inactive end of each transect under its host sheet. Depth
    // testing takes care of the exposed bank, broken ice and missing holes.
    let y=level+wave.x+rise-.045*(1.-grounding)-.013*(1.-fade);
    return vec3(xz.x,y,xz.y);
}

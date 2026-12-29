struct Wake {
    point:vec4<f32>, // retained world position, ring radius
    wave:vec4<f32>, // bearing, width, amplitude, foam
    phase:vec4<f32>, // same game-XY periodic origin as the main surface
    depth:array<vec2<f32>,16>, // signed depths at the two strip edges
};
@group(1) @binding(3) var<storage,read> wakes:array<Wake>;
fn wake_depth(index:u32,uv:vec2<f32>)->f32 {
    let t=fract(uv.x)*16.;
    let i=u32(floor(t));
    let a=wakes[index].depth[i];
    let b=wakes[index].depth[(i+1u)%16u];
    let q=mix(a,b,fract(t));
    return mix(q.x,q.y,uv.y);
}
fn wake_offset(w:Wake,uv:vec2<f32>)->vec2<f32> {
    let a=uv.x*SEA_TAU+w.wave.x;
    let r=max(.07,w.point.w+(uv.y-.5)*w.wave.y);
    return vec2(cos(a),sin(a))*r;
}
// The stern-quarter arcs of successive expanding packets form the two
// arms of the wake. A broader, much weaker tail marks the aerated centre.
fn wake_wing(forward:f32)->f32 {
    return 1.-smoothstep(.12,.68,abs(forward+.38));
}
// Sample stationary metre-scale eddies in the same 1280 m phase lattice
// as the water. Overlapping packets share the texture at a room rebase.
fn wake_hash(p:vec2<i32>)->f32 {
    let v=vec2<u32>(((p%4096)+4096)%4096);
    var h=v.x*1664525u+v.y*1013904223u+0x9e3779b9u;
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    return f32(h>>8u)/16777216.;
}
fn wake_noise(p:vec2<f32>)->f32 {
    let i=vec2<i32>(floor(p));
    let f=fract(p);
    let t=f*f*(3.-2.*f);
    return mix(mix(wake_hash(i),wake_hash(i+vec2(1,0)),t.x),
               mix(wake_hash(i+vec2(0,1)),wake_hash(i+vec2(1,1)),t.x),t.y);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let w=wakes[vertex_instance_index];
    let xz=wake_offset(w,uv);
    let phase=w.phase.xy+vec2(xz.x,-xz.y);
    let depth=wake_depth(vertex_instance_index,uv);
    let ice=shore_sample(phase/40.).w;
    let shoal=smoothstep(0.,.24,depth)*(1.-ice*.95);
    let a=sea_band(phase,0u).displacement;
    let b=sea_band(phase,1u).displacement;
    let c=sea_band(phase,2u).displacement;
    let tide=water_stage(phase/40.).x;
    let horizontal=(a.yz+b.yz+c.yz*.4)*shoal*.58;
    let wave=(a.x+b.x+c.x*.4)*shoal*(1.-ice*.8);
    // The foam rides near the water surface. Avoid a deep annular trough
    // or a raised strip boundary when the water and wake samples differ.
    let cross=1.-abs(uv.y*2.-1.);
    let ridge=w.wave.z*.28*cross*cross*wake_wing(cos(uv.x*SEA_TAU))*shoal;
    let level=climate.ground.w+tide+wave+.025+ridge;
    return vec3(w.point.x+xz.x+horizontal.x,level,w.point.z+xz.y-horizontal.y);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let w=wakes[s.instance_index];
    let forward=cos(s.uv.x*SEA_TAU);
    let wing=wake_wing(forward);
    let tail=smoothstep(.65,1.,-forward);
    let cross=s.uv.y-.5;
    // Feather both swept edges. Torn ribs join at the wake envelope, and
    // the thinner secondary streaks break up into pores as the wake ages.
    let edge=1.-smoothstep(.21,.49,abs(cross));
    let xz=wake_offset(w,s.uv);
    let phase=w.phase.xy+vec2(xz.x,-xz.y);
    let eddy=wake_noise(phase*3.2);
    let grain=wake_noise(phase*12.8+vec2(eddy*1.7,-eddy*2.3));
    let detail=1.-smoothstep(.035,.15,max(length(dpdx(phase)),length(dpdy(phase))));
    let fine=mix(.5,grain,detail);
    let fold=cross+(eddy-.5)*.50+(fine-.5)*.10;
    let ribbon=1.-smoothstep(.025,.20,abs(fold+.04));
    let stream=(1.-smoothstep(.016,.105,abs(fold-.24)))*.45;
    let lace=smoothstep(.31,.72,eddy*.74+fine*.26);
    let flecks=smoothstep(.58,.87,fine)*smoothstep(.26,.60,eddy);
    let foam=(ribbon+stream)*lace+flecks*.34;
    let bubbles=smoothstep(.33,.66,eddy+fine*.22);
    let depth=wake_depth(s.instance_index,s.uv);
    let ice=shore_sample(phase/40.).w;
    let open=smoothstep(.015,.14,depth)*(1.-smoothstep(.22,.49,ice));
    // Preserve the native age and velocity attenuation, including the
    // quiet remnants of a wake when the boat slows or changes direction.
    let energy=w.wave.w*smoothstep(.035,.18,w.wave.w);
    let disturbed=wing*(.07*bubbles+.78*foam)+tail*.17*bubbles;
    let alpha=min(.52,disturbed*energy)*edge*open;
    let light=.23+.77*climate.sun.w;
    let sparkle=flecks*climate.solar.w*.075;
    let color=mix(vec3(.35,.55,.59),vec3(.85,.93,.91),smoothstep(.12,.82,foam))*light+climate.solar.rgb*sparkle;
    return thinned(vec4(color,alpha*smoothstep(s.position.y-.05,s.position.y+.04,u.camera.y)),s);
}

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
    let wave=(a.x+b.x+c.x*.4)*shoal;
    let wiggle=w.wave.z*cos((uv.y-.5)*SEA_TAU)*pow(abs(sin(uv.x*SEA_TAU)),1.5);
    let level=climate.ground.w+tide+wave+.025+wiggle;
    return vec3(w.point.x+xz.x+horizontal.x,level,w.point.z+xz.y-horizontal.y);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let w=wakes[s.instance_index];
    let a=s.uv.x*SEA_TAU;
    let side=pow(abs(sin(a)),1.5);
    let lobes=.76+.24*sin(a*13.+w.point.w*4.2);
    let cross=abs(s.uv.y-.5);
    let ripple=exp(-pow((cross-.08)/.065,2.))*.52+exp(-pow(cross/.23,2.))*.16;
    let holes=.6+.4*sin(a*47.+sin(a*19.)*3.+s.uv.y*30.);
    let depth=wake_depth(s.instance_index,s.uv);
    let xz=wake_offset(w,s.uv);
    let ice=shore_sample((w.phase.xy+vec2(xz.x,-xz.y))/40.).w;
    let open=smoothstep(.015,.14,depth)*(1.-smoothstep(.22,.49,ice));
    let alpha=min(.66,side*lobes*ripple*w.wave.w*(.58+.47*holes)*.94)*open;
    let color=mix(vec3(.47,.81,.79),vec3(.92,.98,.94),climate.sun.w);
    return vec4(color,alpha*smoothstep(s.position.y-.05,s.position.y+.04,u.camera.y));
}

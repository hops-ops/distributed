struct SwashCell {
    pos:vec4<f32>,
    state:vec4<f32>, // foam, depth, wetness
};
@group(1) @binding(1) var<storage,read> runup:array<SwashCell>;
const NX=10u;const NY=14u;
fn index(uv:vec2<f32>,tile:u32)->u32{
    let x=u32(round(uv.x*f32(NX-1u)));let y=u32(round(uv.y*f32(NY-1u)));
    return tile*NX*NY+y*NX+x;
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return runup[index(uv,vertex_instance_index)].pos.xyz;
}
fn fade_cell(uv:vec2<f32>,tile:u32)->vec2<f32>{
    let at=uv*vec2(f32(NX-1u),f32(NY-1u));
    let p=clamp(vec2<u32>(floor(at)),vec2(0u),vec2(NX-2u,NY-2u));
    let i=tile*NX*NY+p.y*NX+p.x;
    let f=at-vec2<f32>(p);
    let a=vec2(runup[i].pos.w,runup[i].state.x);let b=vec2(runup[i+1u].pos.w,runup[i+1u].state.x);
    let c=vec2(runup[i+NX].pos.w,runup[i+NX].state.x);let d=vec2(runup[i+NX+1u].pos.w,runup[i+NX+1u].state.x);
    return mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let data=fade_cell(s.uv,s.instance_index);
    let p=s.uv*vec2(21.,29.);
    let lace=abs(sin(p.x*4.2+sin(p.y*3.1))+sin(p.y*3.4+sin(p.x*.9)));
    let foam=clamp(data.y*3.5,0.,1.)*exp(-lace*1.4);
    let edge=smoothstep(0.,.12,s.uv.x)*(1.-smoothstep(.88,1.,s.uv.x))*smoothstep(0.,.12,s.uv.y)*(1.-smoothstep(.90,1.,s.uv.y));
    let color=mix(vec3(.025,.25,.22),vec3(.76,.91,.89),foam)*(.42+.58*climate.sun.w);
    return thinned(vec4(color,data.x*edge*smoothstep(s.position.y-.05,s.position.y+.04,u.camera.y)),s);
}

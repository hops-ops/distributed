struct SeaCell {displacement:vec4<f32>,shading:vec4<f32>};
@group(0) @binding(1) var<storage,read> rows:array<Fourier>;
@group(0) @binding(2) var<storage,read_write> cells:array<SeaCell>;
@compute @workgroup_size(32) fn main(@builtin(local_invocation_id) local:vec3<u32>,@builtin(workgroup_id) group:vec3<u32>){
    let lane=local.x;let x=group.x;let z=fft_reverse(lane);let band=group.y;
    fft_tile[lane]=rows[band*1024u+z*32u+x];
    fft_in_place(lane);
    let r=fft_tile[lane];let chop=params.clock.z;
    let xx=r.b.z*chop;let zz=r.b.w*chop;let xz=r.a.w*chop;
    let jac=(1.+xx)*(1.+zz)-xz*xz;
    let slope=r.b.xy/max(vec2(1.+xx,1.+zz),vec2(0.2));
    let source=clamp((0.84-jac)*2.8,0.,1.)*params.clock.w;
    cells[band*1024u+lane*32u+x]=SeaCell(vec4(r.a.x,r.a.y*chop,r.a.z*chop,source),vec4(slope,jac,dot(slope,slope)));
}

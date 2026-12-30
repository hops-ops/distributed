// Project each conifer along the light direction onto the actual slope.
// A byte of contiguous low bits encodes strength. Atomic OR is therefore
// an order-independent maximum even where four stamps share a word.
@group(0) @binding(0) var<uniform> size:vec4<u32>;
@group(0) @binding(2) var<storage,read> trees:array<vec4<f32>>;
@group(0) @binding(3) var<storage,read_write> coverage:array<atomic<u32>>;
// A first dispatch allocates exactly one page for any number of
// overlapping stamps. A second dispatch writes the shadow into it.
// Allocation order cannot affect the shadow value.
fn reserve(p:vec2<u32>){
    let index=grovePage(p);
    if atomicMax(&coverage[index],1u)==0u {
        let start=16384u+4096u*atomicAdd(&coverage[0],1u);
        if start+4096u<=arrayLength(&coverage) {
            atomicStore(&coverage[index],start);
        }
    }
}
@compute @workgroup_size(8,8)
fn main(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_id) lane:vec3<u32>) {
    let i=group.x+group.y*256u;
    if i>=size.x {return;}
    let tree=trees[i];
    let sunRay=vec2(56.,-39.)/38.;
    let dir=normalize(sunRay);
    let lower=vec2<i32>(floor(tree.xz/GROVE_PIXEL))+GROVE_ORIGIN-vec2(5,19);
    if size.y==0u {
        if all(lane.xy<vec2(2u)){
            reserve(vec2<u32>(lower)+lane.xy*vec2(31u,23u));
        }
        return;
    }
    for(var j=0;j<3;j++){
        for(var k=0;k<4;k++){
            let pixel=lower+vec2<i32>(lane.xy)+vec2(k*8,j*8);
            let xz=(vec2<f32>(pixel-GROVE_ORIGIN)+.5)*GROVE_PIXEL;
            let d=xz-tree.xz;
            let w=abs(dot(d,vec2(-dir.y,dir.x)));
            if w>tree.w*.32+.88 {continue;}
            let h=chartHeight(xz*vec2(1.,-1.))-tree.y;
            let t=(dot(d,dir)/length(sunRay)+h)/tree.w;
            let radius=max(0.,(.249-.194*t)*tree.w);
            let cone=(1.-smoothstep(radius-.87,radius+.94,w))*smoothstep(-.09,.22,t)*(1.-smoothstep(.86,1.071,t));
            let foot=1.-smoothstep(.0,.329*tree.w,length(d));
            let intensity=clamp(max(cone*.86,foot)+.08*foot,0.,1.);
            let mask=(1u<<u32(round(intensity*8.)))-1u;
            if mask>0u {
                let offset=atomicLoad(&coverage[grovePage(vec2<u32>(pixel))]);
                let index=groveSample(vec2<u32>(pixel));
                if offset>1u { atomicOr(&coverage[offset+index/4u],mask<<((index&3u)*8u)); }
            }
        }
    }
}

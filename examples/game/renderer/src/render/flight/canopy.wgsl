// Project each conifer along the light direction onto the actual slope.
// A byte of contiguous low bits encodes strength. Atomic OR is therefore
// an order-independent maximum even where four stamps share a word.
@group(0) @binding(0) var<uniform> size:vec4<u32>;
@group(0) @binding(2) var<storage,read> trees:array<vec4<f32>>;
@group(0) @binding(3) var<storage,read_write> coverage:array<atomic<u32>>;
@compute @workgroup_size(8,8)
fn main(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_id) lane:vec3<u32>) {
    let i=group.x+group.y*256u;
    if i>=size.x {return;}
    let tree=trees[i];
    let sunRay=vec2(56.,-39.)/38.;
    let dir=normalize(sunRay);
    let west=tree.x< -14000.;
    let offset=select(vec2(0.),vec2(16320.,1408.),west);
    let center=vec2(2048,select(2048,5120,west));
    let lower=vec2<i32>(floor((tree.xz+offset)/1.375))+center-vec2(5,19);
    for(var j=0;j<3;j++){
        for(var k=0;k<4;k++){
            let pixel=lower+vec2<i32>(lane.xy)+vec2(k*8,j*8);
            if any(pixel<vec2(0,select(0,4096,west))) || any(pixel>=vec2(4096,select(4096,6144,west))){continue;}
            let xz=(vec2<f32>(pixel-center)+.5)*1.375-offset;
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
            let index=u32(pixel.x+pixel.y*4096);
            if mask>0u { atomicOr(&coverage[index/4u],mask<<((index&3u)*8u)); }
        }
    }
}

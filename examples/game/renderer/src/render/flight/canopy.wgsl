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
fn stamp(pixel:vec2<i32>,strength:f32){
    let mask=(1u<<u32(round(clamp(strength,0.,1.)*8.)))-1u;
    if mask>0u {
        let offset=atomicLoad(&coverage[grovePage(vec2<u32>(pixel))]);
        let index=groveSample(vec2<u32>(pixel));
        if offset>1u {atomicOr(&coverage[offset+index/4u],mask<<((index&3u)*8u));}
    }
}

// Project a whole roof into the same sparse map as the tree crowns.
// The swept rectangle is bounded by its four axis faces and two faces
// parallel to the sun ray. Round towers instead cast a capsule.
fn roof(i:u32,lane:vec2<u32>,sunRay:vec2<f32>){
    let at=trees[size.x+2u*i];
    let shape=trees[size.x+2u*i+1u];
    let span=shape.xy;
    let run=sunRay*at.w;
    let extent=span+abs(run)*.5+vec2(3.);
    let centre=at.xz+.5*run;
    let a=vec2<i32>(floor((centre-extent)/GROVE_PIXEL))+GROVE_ORIGIN;
    let b=vec2<i32>(ceil((centre+extent)/GROVE_PIXEL))+GROVE_ORIGIN;
    if size.y==0u {
        if all(lane<vec2(2u)){
            reserve(vec2<u32>(select(a,b,lane>vec2(0u))));
        }
        return;
    }
    let edge=normalize(vec2(-sunRay.y,sunRay.x));
    for(var y=a.y+i32(lane.y);y<=b.y;y+=8){
        for(var x=a.x+i32(lane.x);x<=b.x;x+=8){
            let pixel=vec2(x,y);
            let p=(vec2<f32>(pixel-GROVE_ORIGIN)+.5)*GROVE_PIXEL;
            let rise=chartHeight(p*vec2(1.,-1.))-at.y;
            let d=p-centre+sunRay*rise;
            let box=abs(d)-span-abs(run)*.5;
            let side=abs(dot(d,edge))-dot(span,abs(edge));
            let prism=max(side,max(box.x,box.y));
            let k=clamp(dot(d,run)/dot(run,run),-.5,.5);
            let tower=length(d-run*k)-span.x;
            let distance=select(prism,tower,shape.z>.5);
            let falloff=1.-smoothstep(at.w-1.,at.w,rise);
            stamp(pixel,(1.-smoothstep(-.81,.81,distance))*.9*falloff);
        }
    }
}

@compute @workgroup_size(8,8)
fn main(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_id) lane:vec3<u32>) {
    let i=group.x+group.y*256u;
    if i>=size.x+size.z {return;}
    let sunRay=vec2(56.,-39.)/38.;
    if i>=size.x {roof(i-size.x,lane.xy,sunRay);return;}
    let tree=trees[i];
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
            stamp(pixel,intensity);
        }
    }
}

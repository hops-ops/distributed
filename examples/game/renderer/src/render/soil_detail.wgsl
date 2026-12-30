// The cut bed, bank and shore history share a water datum. All texture
// frequencies wrap on the 32-room phase lattice, including negative rooms.
@group(1) @binding(2) var<storage,read> burn_data:array<u32>;
@group(1) @binding(3) var<storage,read> verge_data:array<u32>;

// The compressed centre reflects a little more light than the two soft
// shoulders. Parallel grooves and diagonal tread blocks run along the
// wheel path, continuously over the local terrain and tile origin.
fn wheel_cut(p:vec2<f32>,line:vec4<f32>,radius:f32,aa:f32)->vec4<f32> {
    let axis=line.zw-line.xy;
    let unit=axis*inverseSqrt(max(.0001,dot(axis,axis)));
    let n=vec2(-unit.y,unit.x);
    let d=p-line.xy;
    let along=dot(d,unit);
    let delta=d-clamp(along,0.,length(axis))*unit;
    let r=length(delta)/radius;
    let a=clamp(aa/radius,.02,.72);
    let f=dot(delta,n)/radius;
    let tread=smoothstep(.2,.76,sin((along-.038*abs(f))*65.))*(1.-smoothstep(.014,.047,aa));
    let ribs=1.-smoothstep(.03,.13+a,abs(r-.46));
    let bed=1.-smoothstep(.72-a,1.12+a,r);
    let lip=1.-smoothstep(.07,.31+a,abs(r-1.16));
    let depth=bed*(.93-.22*tread+.14*ribs);
    let slope=-n*sign(f)*(.59*lip+.20*ribs*sign(r-.46))+.074*tread*bed*unit;
    return vec4(slope,depth,lip);
}
fn ground_ruts(p:vec2<f32>,aa:f32)->vec4<f32> {
    var cuts=vec4(0.);
    let count=u32(climate.contacts[0].z);
    for(var i=0u;i<count;i++) {
        let j=49u+3u*i;
        let m=climate.contacts[j];
        let delta=p-m.xy;
        if m.w>=0. || dot(delta,delta)>5.76 { continue; }
        for(var k=1u;k<=2u;k++) {
            let layer=wheel_cut(p,climate.contacts[j+k],-m.w,aa)*m.z;
            if layer.z+.28*layer.w>cuts.z+.28*cuts.w {cuts=layer;}
        }
    }
    return cuts*(1.-smoothstep(.058,.22,aa));
}

// The colour runs evenly from vertex to vertex. Without the spots its limit is a straight line.
fn moss_hint(s:VertexOut,spots:f32)->bool{
    return s.color.g>s.color.r*(1.05+.12*spots) && s.local_normal.y>.55;
}
fn s6k_srgb(c:vec3<f32>)->vec3<f32>{
    let lo=c/12.92;
    let hi=pow((c+vec3(.055))/1.055,vec3(2.4));
    return select(hi,lo,c<=vec3(.04045));
}

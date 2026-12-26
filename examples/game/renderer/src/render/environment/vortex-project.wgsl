fn project_vertex(input:VertexOut, original:vec3<f32>)->VertexOut {
    var out=input;
    let pos=vec2(input.uv.x*.5+.5,input.uv.y)*vec2<f32>(VORTEX_SIZE)-.5;
    let p=vec2<i32>(floor(pos));
    let f=fract(pos);
    var depth=0.; var weight=0.;
    for(var y=0;y<2;y++){
        for(var x=0;x<2;x++){
            let q=vec2<u32>(clamp(p+vec2(x,y),vec2(0),vec2<i32>(VORTEX_SIZE)-1));
            let sample=volume_pixels[q.y*VORTEX_SIZE.x+q.x];
            let a=unpack4x8unorm(sample.x).a*select(1.-f.x,f.x,x==1)*select(1.-f.y,f.y,y==1);
            depth+=a*bitcast<f32>(sample.y);weight+=a;
        }
    }
    if weight>.002 {
        let ray=normalize(input.position-vortex.eye.xyz);
        let point=vortex.eye.xyz+ray*depth/weight;
        let clip=u.projection*u.view*vec4(point,1.);
        out.clip.z=clamp(clip.z/max(.0001,clip.w),0.,1.)*out.clip.w;
    }
    return out;
}

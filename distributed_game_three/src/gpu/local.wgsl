// Keep a short penumbra around bright particles and lift the shaded side of
// objects. Gather two rings from the resolved frame in the same pass that
// develops it. No intermediate downsample, blur or exposure textures.
fn exposure(color:vec3<f32>,uv:vec2<f32>)->vec4<f32> {
    let size=vec2<f32>(textureDimensions(input_texture));
    let luminance=vec3(.2126,.7152,.0722);
    var base=dot(color,luminance)*4.;
    var glow=vec3(0.);
    let step=clamp(.0026*size.y,1.,3.)/size;
    for(var i=0;i<8;i++){
        let outer=(i&1)==1;
        let coord=array<vec2<f32>,8>(vec2(1.,0.),vec2(1.,1.),vec2(0.,1.),vec2(-1.,1.),
                        vec2(-1.,0.),vec2(-1.,-1.),vec2(0.,-1.),vec2(1.,-1.));
        let d=coord[i]*step*select(1.,2.2,outer);
        let c=max(vec3(0.),textureSampleLevel(input_texture,input_sampler,uv+d,0.).rgb);
        base+=min(dot(c,luminance),.8);
        glow+=min(max(c-1.25,vec3(0.)),vec3(3.))*select(.026,.012,outer);
    }
    // Preserve dark interiors and the night sky.
    let stops=log2(max(base/12.,.002));
    let lift=exp2(LIFT*smoothstep(-5.6,-3.6,stops)*(1.-smoothstep(-3.2,-1.2,stops)));
    return vec4(glow,lift);
}

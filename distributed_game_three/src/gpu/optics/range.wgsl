// One conservative bound for each group of 4×4 texels. Clamping the final
// group is required for odd scene widths, including dynamic resolutions.
fn effect(uv:vec2<f32>)->vec4<f32> {
    let size=vec2<i32>(textureDimensions(input_texture));
    let p=vec2<i32>(uv*vec2<f32>((size+3)/4))*4;
    var least=65504.;
    var most=0.;
    for(var y=0;y<4;y++){
        for(var x=0;x<4;x++){
            let s=textureLoad(input_texture,min(size-1,p+vec2(x,y)),0);
            let bounds=select(s.xy,s.ww,params[0].x>0.);
            least=min(least,bounds.x);
            most=max(most,bounds.y);
        }
    }
    return vec4(least,most,0.,1.);
}

// How bright each part of the frame is, in stops: the mean, and that of its square.
fn effect(uv:vec2<f32>)->vec4<f32> {
    let size=vec2<f32>(textureDimensions(input_texture));
    var sum=vec2(0.);
    for(var i=0;i<16;i++) {
        let at=uv+(vec2(f32(i&3),f32(i>>2u))-1.5)*.25*params[0].xy;
        let color=textureLoad(input_texture,vec2<i32>(clamp(at,vec2(0.),vec2(.9999))*size),0).rgb;
        let stops=log2(max(dot(color,vec3(.2126,.7152,.0722)),.002));
        sum+=vec2(stops,stops*stops);
    }
    return vec4(sum/16.,0.,1.);
}

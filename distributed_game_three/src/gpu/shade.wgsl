// Contact-only reconstruction for a temporal view without transport.
fn effect(uv:vec2<f32>)->vec4<f32> {
    let p=vec2<i32>(uv*vec2<f32>(textureDimensions(input_texture)));
    let color=textureLoad(input_texture,p,0);
    return vec4(color.rgb*contact_light(history_texture,p,color),color.a);
}

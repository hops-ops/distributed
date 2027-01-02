// The skin laid out flat in its atlas: the light of the lamps that falls on each place, by
// the shape of the body alone. Pores are finer than a texel here, and only their own light
// shows them. The fill light is as good as the same 4 mm further on, so it stays out of
// this (`without_sky` in stage.wgsl).
// Alpha is how many millimetres of skin the texel spans, the body being as large and as
// bent as it is now, and none where there is no skin. The light is multiplied by it: what
// is read between texels is weighed by it, and the edge of an island does not darken.
fn deform(position:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return position;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let span=max(.3,1000.*sqrt(length(cross(dpdx(s.position),dpdy(s.position)))));
    let n=normalize((vec4(s.normal,0.)*u.view).xyz);
    var light=vec3(0.);
    for(var i=0u;i<light_count();i++) {
        if !vesper_shines(i) {continue;}
        let lamp=vesper_light(s,i);
        let along=dot(n,(vec4(lamp.way,0.)*u.view).xyz);
        if along>0. {light+=along*transform_light_color(s,i,lamp.color);}
    }
    return vec4(light*.31831,1.)*span;
}

// A hair of a beard goes with the skin, which moves before the joints do.
fn deform(position:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    var skin=vec3(0.);
    if PORTRAIT && uv.y<0. && u.custom[7].x==5. && u.custom[7].y>=2. {
        let hair=u32(u.custom[8].x)+u32(-uv.y)-1u;
        skin=skin_morph(tsl_vertex_index,vec3(0.),whiskers[hair].xyz,vec4(0.),vec4(0.)).normal;
    }
    return vesper_grown(position,normal,uv,skin);
}

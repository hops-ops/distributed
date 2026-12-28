// The shadow of a tree. So many sprays of an old one lie over one another that the
// sun would find no way down past all of them: most of their tufts cast none.
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    // The engine turns the chart of a shadow upside down.
    let uv=vec2(s.uv.x,1.-s.uv.y);
    if uv.y<0. {return base;}
    let kind=plant_kind(uv);
    if bare(kind) {return vec4(step(0.,spray(uv,.02).inside+.01));}
    if kind==0 && leaf_hash(floor(uv*vec2(1.4,1.25)+.5)+5.)<.79 {return vec4(0.);}
    return vec4(step(0.,spray(uv,.05).inside));
}

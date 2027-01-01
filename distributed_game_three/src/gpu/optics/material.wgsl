// Opaque lit materials reserve the HDR alpha range [2.25,4.25) for their
// effective BRDF. Exact half-float steps retain five bits of perceptual
// roughness and three bits of metalness. The second unit range marks a
// material that already evaluates its own transmission and reflection.
// Alpha from one to two carries the existing fibre scatter response.
fn dg_pack_material(roughness:f32,metalness:f32)->f32 {
    let r=round(clamp(roughness,0.,1.)*31.);
    let m=round(clamp(metalness,0.,1.)*7.);
    return 2.25+(8.*r+m)/256.;
}
fn dg_material(alpha:f32)->vec2<f32> {
    if alpha<2.25 || alpha>=4.25 {return vec2(.95,0.);}
    let code=round(fract(alpha-2.25)*256.);
    return vec2(max(.045,floor(code/8.)/31.),(code-8.*floor(code/8.))/7.);
}
fn dg_scatter(alpha:f32)->f32 {
    return select(clamp(alpha-1.,0.,1.),0.,alpha>=2.25);
}
// A pane with an authored interior/transmission solution still receives
// a correction from nearby reflected objects. Keep its room visible.
fn dg_transport_weight(alpha:f32)->f32 {
    return select(1.,.18,alpha>=3.25 && alpha<4.25);
}
fn dg_gloss(material:vec2<f32>)->f32 {
    let coherence=1.-smoothstep(.34,.88,material.x);
    return coherence*coherence*mix(.34,1.,material.y);
}
// Broad lobes still see the environment, but no longer resolve individual
// screen-space objects or warrant the cost and noise of a traced ray.
fn dg_trace_definition(roughness:f32)->f32 {
    return 1.-smoothstep(.48,.70,roughness);
}

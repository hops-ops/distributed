// Read back what scatter.rs has blurred. The shares of the light that comes out where it
// went in, about .25 mm away (`vesper_nearby`: finer than a texel), and .6, 1.2 and 2.5 mm
// away, for red, green and blue. They add up to 1, and are the closest to Burley's profile
// (2015) with the distances that "nobody" by Ediz Ege Mercan (MIT) has for skin with 2% of
// blood: .36, .128 and .096 mm, see vesper/THIRD_PARTY_LICENSES.md. Those that Jensen and
// others measured on skin (2001) are two to three times as long, and look like wax.
// `skin_light` and `skin_sampler` are bound in `Programs::new`.
fn vesper_scatter(uv:vec2<f32>) {
    // Several figures share the picture (`Tile` in scatter.rs).
    let tile=u.custom[8].xyz;
    let at=vec2(tile.x+uv.x*tile.z,1.-tile.y-uv.y*tile.z);
    let near=textureSampleLevel(skin_light,skin_sampler,at,0.);
    // The toes of open shoes have no place of their own on the atlas.
    if near.a<=0. {return;}
    let wide=textureSampleLevel(skin_light,skin_sampler,at,1.);
    let far=textureSampleLevel(skin_light,skin_sampler,at,2.);
    // The cheek is 12 mm out from the side of the nose.
    let beside=textureSampleLevel(skin_light,skin_sampler,at+vec2(.015*sign(uv.x-.2497)*tile.z,0.),2.);
    vesper_beside=beside.rgb/max(beside.a,1.e-6);
    vesper_own=vec3(.127,.337,.423);
    vesper_soft=vec3(.281,.473,.495);
    vesper_glow=vec3(.259,.169,.073)*near.rgb/near.a
               +vec3(.262,.021,.009)*wide.rgb/max(wide.a,1.e-6)
               +vec3(.071,0.,0.)*far.rgb/max(far.a,1.e-6);
}

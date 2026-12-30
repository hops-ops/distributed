// Read back what scatter.rs has blurred. The shares of the light that comes out where it
// went in, and from about .5, 1.4 and 4 mm away, for red, green and blue. They add up to 1.
// They are the closest to Burley's profile (2015) for the reflectance and the mean free
// path that Jensen and others measured on skin (2001): .44, .22, .13 and 3.67, 1.37, .68 mm.
@group(1) @binding(0) var skin_light:texture_2d<f32>;
@group(1) @binding(1) var skin_sampler:sampler;
fn vesper_scatter(uv:vec2<f32>) {
    let at=vec2(uv.x,1.-uv.y);
    let near=textureSampleLevel(skin_light,skin_sampler,at,0.);
    // The toes of open shoes have no place of their own on the atlas.
    if near.a<=0. {return;}
    let wide=textureSampleLevel(skin_light,skin_sampler,at,1.);
    let far=textureSampleLevel(skin_light,skin_sampler,at,2.);
    vesper_own=vec3(.099,.253,.474);
    vesper_glow=vec3(.201,.396,.457)*near.rgb/near.a
               +vec3(.363,.319,.067)*wide.rgb/max(wide.a,1.e-6)
               +vec3(.337,.032,.002)*far.rgb/max(far.a,1.e-6);
}

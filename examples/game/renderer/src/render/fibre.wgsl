// The opaque material can return some indirect light to a patch of
// fur or down. The photographic pass consumes the excess over alpha 1.
var<private> fibre_fill:f32;
fn scatter_fibres(fill:f32,distance:f32) {
    fibre_fill=fill*(1.-smoothstep(3.8,7.2,distance));
}

// Continuous noise for fur, feather barbs and the leather between stitches.
fn strand_hash(q:vec2<f32>)->f32 {
    var a=fract(q.xyx*vec3(.1031,.103,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn comb(q:vec2<f32>)->f32 {
    let cell=floor(q);
    let t=smoothstep(vec2(0.),vec2(1.),fract(q));
    return mix(mix(strand_hash(cell),strand_hash(cell+vec2(1.,0.)),t.x),
               mix(strand_hash(cell+vec2(0.,1.)),strand_hash(cell+vec2(1.)),t.x),t.y)-.5;
}

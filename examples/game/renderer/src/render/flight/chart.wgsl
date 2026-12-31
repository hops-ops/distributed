@group(1) @binding(1) var<storage,read> chart:array<SurveyPost>;
fn groundAt(i:u32)->f32{return chart[i].height;}
fn lightingAt(i:u32)->vec2<f32>{
    return unpack2x16float(chart[i].light);
}
// Bilinear filtering smooths the shadow transition across adjacent
// triangles. Compare with the actual sample height so a treetop can
// catch the sun while its trunk is still in the valley shadow.
fn ridgeLight(p:vec3<f32>)->vec2<f32>{
    let c=chartCell(p.xz*vec2(1.,-1.));
    let i=chartIndex(c);
    let f=fract(c);
    let light=mix(mix(lightingAt(i),lightingAt(i+1u),f.x),
                  mix(lightingAt(i+COLS),lightingAt(i+COLS+1u),f.x),f.y);
    let direct=smoothstep(-2.2,1.97,p.y-light.x);
    return vec2(direct,light.y);
}

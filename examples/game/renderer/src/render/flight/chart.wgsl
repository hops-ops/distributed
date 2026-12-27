// Coordinates on the real, seed-specific navigation chart. The inner
// 468 cells are 6 m wide. Across the channel the grid steps to 18 m.
// At the horizon, invert the quadratic spacing used in islands::axis.
@group(1) @binding(1) var<storage, read> chart:array<vec2<f32>>;
fn chartCell(xy:vec2<f32>)->vec2<f32>{
    let d=abs(xy);
    let coarse=234.+max(d-1404.,vec2(0.))/18.;
    let delta=max(d-3204.,vec2(0.));
    let farCell=334.+(sqrt(324.+4.96*delta)-18.)/2.48;
    let i=select(select(d/6.,coarse,d>vec2(1404.)),farCell,d>vec2(3204.));
    return clamp(380.+sign(xy)*i,vec2(0.),vec2(759.99));
}
fn chartIndex(cell:vec2<f32>)->u32{
    let ij=vec2<u32>(cell);
    return ij.y*761u+ij.x;
}
fn chartHeight(xy:vec2<f32>)->f32{
    let c=chartCell(xy);
    let f=fract(c);
    let i=chartIndex(c);
    let a=chart[i+1u].x;
    let b=chart[i+761u].x;
    let lo=chart[i].x*(1.-f.x-f.y)+a*f.x+b*f.y;
    let hi=chart[i+762u].x*(f.x+f.y-1.)+a*(1.-f.y)+b*(1.-f.x);
    return select(lo,hi,f.x+f.y>1.);
}

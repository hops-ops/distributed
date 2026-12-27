// Coordinates on the real, seed-specific navigation chart. The inner
// 468 cells are 6 m wide. Across the channel the grid steps to 18 m.
// At the horizon, invert the quadratic spacing used in islands::axis.
struct SurveyPost {height:f32, light:u32, slope:u32,}
fn axisMetres(grid:vec2<f32>)->vec2<f32>{
    let i=abs(grid);
    let excess=max(i-334.,vec2(0.));
    return sign(grid)*(min(i,vec2(234.))*6.+max(i-234.,vec2(0.))*18.+1.24*excess*excess);
}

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
    let a=groundAt(i+1u);
    let b=groundAt(i+761u);
    let lo=groundAt(i)*(1.-f.x-f.y)+a*f.x+b*f.y;
    let hi=groundAt(i+762u)*(f.x+f.y-1.)+a*(1.-f.y)+b*(1.-f.x);
    return select(lo,hi,f.x+f.y>1.);
}

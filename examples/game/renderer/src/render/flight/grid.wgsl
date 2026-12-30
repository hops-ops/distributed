// A single rectangular survey spans both coasts. Positive chart Y is
// north. The offsets and density changes match islands::{axis,easting}.
struct SurveyPost {height:f32, light:u32, slope:u32,}
const ORIGIN=vec2(804.,380.);
const COLS=1185u;
const GRID_SIZE=vec2(COLS,761u);
fn axisMetres(grid:vec2<f32>)->vec2<f32>{
    let i=abs(grid);
    let spread=max(i-334.,vec2(0.));
    let seam=select(vec2(0.),vec2(424.,0.),grid.x<0.);
    let extra=max(spread-seam,vec2(0.));
    let ocean=select(0.,min(216.,spread.x)*36.,grid.x<0.);
    return sign(grid)*(min(i,vec2(234.))*6.+max(i-234.,vec2(0.))*18.
        +vec2(ocean,0.)+1.24*extra*extra);
}

fn chartCell(xy:vec2<f32>)->vec2<f32>{
    let d=abs(xy);
    let coarse=234.+max(d-1404.,vec2(0.))/18.;
    let delta=max(d-3204.,vec2(0.));
    let farCell=334.+(sqrt(324.+4.96*delta)-18.)/2.48;
    var i=select(select(d/6.,coarse,d>vec2(1404.)),farCell,d>vec2(3204.));
    if xy.x< -3204. {
        let crossing=min(216.,delta.x/54.);
        let coast=clamp((delta.x-11664.)/18.,0.,208.);
        let horizon=max(0.,delta.x-15408.);
        i.x=334.+crossing+coast+(sqrt(324.+4.96*horizon)-18.)/2.48;
    }
    return clamp(ORIGIN+sign(xy)*i,vec2(0.),vec2<f32>(GRID_SIZE)-1.01);
}
fn chartIndex(cell:vec2<f32>)->u32{
    let ij=vec2<u32>(cell);
    return ij.y*COLS+ij.x;
}
fn chartHeight(xy:vec2<f32>)->f32{
    let c=chartCell(xy);
    let f=fract(c);
    let i=chartIndex(c);
    let a=groundAt(i+1u);
    let b=groundAt(i+COLS);
    let high=f.x+f.y>1.;
    let base=groundAt(select(i,i+COLS+1u,high));
    let w=select(f,1.-f.yx,high);
    return base+(a-base)*w.x+(b-base)*w.y;
}
// Each occupied page covers 176 m square. The first 256 by 64 words
// address pages, with the unreachable north-west corner reserved as
// the GPU allocator. Layout in XZ, shared by canopy stamping and sampling.
const GROVE_PIXEL=1.375;
const GROVE_ORIGIN=vec2<i32>(16384,4096);
fn grovePage(p:vec2<u32>)->u32{
    let tile=p>>vec2(7u);
    return tile.x+tile.y*256u;
}
fn groveSample(p:vec2<u32>)->u32{
    return (p.x&127u)+((p.y&127u)<<7u);
}

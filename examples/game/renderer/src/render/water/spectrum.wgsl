// Shared periodic spectral cascade addressing.
struct SeaCell { displacement: vec4<f32>, shading: vec4<f32> };
@group(1) @binding(2) var<storage,read> spectrum_grid: array<SeaCell>;
const SEA_TAU: f32 = 6.28318530718;
const SEA_PERIODS = array<f32,4>(80.0,20.0,5.0,1.25);
fn sea_cell(band:u32, i:vec2<i32>)->SeaCell {
    let p=vec2<u32>(i)&vec2(31u);
    return spectrum_grid[band*1024u+p.x+p.y*32u];
}
fn sea_mix(a:SeaCell,b:SeaCell,t:f32)->SeaCell {
    return SeaCell(mix(a.displacement,b.displacement,t),mix(a.shading,b.shading,t));
}
fn sea_band(p:vec2<f32>,band:u32)->SeaCell {
    let pos=p*32.0/SEA_PERIODS[band];
    let i=vec2<i32>(floor(pos));let f=fract(pos);
    return sea_mix(sea_mix(sea_cell(band,i),sea_cell(band,i+vec2(1,0)),f.x),
                   sea_mix(sea_cell(band,i+vec2(0,1)),sea_cell(band,i+vec2(1,1)),f.x),f.y);
}

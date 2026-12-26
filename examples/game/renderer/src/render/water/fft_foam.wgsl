struct SeaCell {displacement:vec4<f32>,shading:vec4<f32>};
struct SeaParameters {clock:vec4<f32>,forcing:vec4<f32>};
@group(0) @binding(0) var<uniform> params:SeaParameters;
@group(0) @binding(1) var<storage,read_write> cells:array<SeaCell>;
@group(0) @binding(2) var<storage,read> previous:array<f32>;
@group(0) @binding(3) var<storage,read_write> next:array<f32>;
const FFT_PERIODS=array<f32,4>(80.,20.,5.,1.25);
fn read_foam(band:u32,p:vec2<i32>)->f32 {
    let i=((p%32)+32)%32;return previous[band*1024u+u32(i.x+i.y*32)];
}
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) global:vec3<u32>){
    let i=global.x;if i>=4096u{return;}
    let band=i/1024u;let x=i%32u;let z=(i%1024u)/32u;
    let dt=params.clock.y;
    let p=vec2(f32(x),f32(z))-dt*vec2(0.19,0.12)*32./FFT_PERIODS[band];
    let j=vec2<i32>(floor(p));let f=fract(p);
    let h=mix(mix(read_foam(band,j),read_foam(band,j+vec2(1,0)),f.x),
        mix(read_foam(band,j+vec2(0,1)),read_foam(band,j+vec2(1,1)),f.x),f.y);
    let old=h*exp(-dt/max(0.1,params.forcing.z));
    let foam=old+(1.-old)*(1.-exp(-cells[i].displacement.w*dt*3.4));
    cells[i].displacement.w=foam;
    next[i]=foam;
}

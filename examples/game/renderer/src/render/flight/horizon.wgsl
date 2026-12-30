// One work item per height post, once per new field. Record the altitude
// below which a ridge blocks the sun, plus a short-range sky view factor.
// Both the trees and the ground use this chart. The samples on the apron
// are still the very same heights as those used for wheel contact.
@group(0) @binding(0) var<storage,read_write> litChart:array<SurveyPost>;
@group(0) @binding(1) var<storage,read> samples:array<f32>;
fn groundAt(i:u32)->f32{return samples[i];}

// Centred differences across both variable-pitch seams. Every patch
// sharing a border reads the same packed slope from this single post.
fn slopeAt(cell:vec2<u32>)->u32{
    let i=vec2<i32>(cell);
    let a=vec2<u32>(max(i-1,vec2(0)));
    let b=min(cell+1u,GRID_SIZE-1u);
    let step=axisMetres(vec2<f32>(b)-ORIGIN)-axisMetres(vec2<f32>(a)-ORIGIN);
    let row=cell.y*COLS;
    let dx=groundAt(row+b.x)-groundAt(row+a.x);
    let dy=groundAt(b.y*COLS+cell.x)-groundAt(a.y*COLS+cell.x);
    return pack2x16float(vec2(-dx,dy)/step);
}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) pos:vec3<u32>){
    if any(pos.xy>=GRID_SIZE){return;}
    let i=pos.x+pos.y*COLS;
    let ground=groundAt(i);
    let xy=axisMetres(vec2<f32>(pos.xy)-ORIGIN);
    var line=ground-24.;
    var sky=1.;
    if ground> -43. {
        // Renderer sun (-56,38,39), expressed in east/north coordinates.
        let dir=normalize(vec2(-56.,-39.));
        let rise=38./length(vec2(56.,39.));
        var travel=5.;
        for(var k=0;k<27;k++){
            let sampleHeight=chartHeight(xy+dir*travel);
            line=max(line,sampleHeight-travel*rise);
            travel=travel*1.13+4.4;
        }
        // Local concavity removes blue skylight independently of direct
        // sunlight. Two radii retain both small ravines and broad valleys.
        var ray=vec2(1.,0.);
        var cover=0.;
        for(var k=0;k<8;k++){
            let near=(chartHeight(xy+ray*13.)-ground)/13.;
            let far=(chartHeight(xy+ray*53.)-ground)/53.;
            let slope=clamp(max(near,far),0.,2.7);
            cover+=slope*inverseSqrt(1.+slope*slope);
            ray=vec2(ray.x-ray.y,ray.x+ray.y)*.70710678;
        }
        sky=clamp(1.-.143*cover,.43,1.);
    }
    let light=pack2x16float(vec2(line,sky));
    litChart[i]=SurveyPost(ground,light,slopeAt(pos.xy));
}

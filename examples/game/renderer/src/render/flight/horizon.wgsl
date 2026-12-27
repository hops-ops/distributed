// One work item per height post, once per new field. Record the altitude
// below which a ridge blocks the sun, plus a short-range sky view factor.
// Both the trees and the ground use this chart. The samples on the apron
// are still the very same heights as those used for wheel contact.
@group(0) @binding(0) var<storage,read_write> litChart:array<vec2<f32>>;
fn axisMetres(grid:vec2<f32>)->vec2<f32>{
    let i=abs(grid);
    let excess=max(i-334.,vec2(0.));
    return sign(grid)*(min(i,vec2(234.))*6.+max(i-234.,vec2(0.))*18.+1.24*excess*excess);
}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) pos:vec3<u32>){
    if any(pos.xy>=vec2(761u)){return;}
    let i=pos.x+pos.y*761u;
    let ground=chart[i].x;
    let xy=axisMetres(vec2<f32>(pos.xy)-380.);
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
    litChart[i]=vec2(ground,bitcast<f32>(light));
}

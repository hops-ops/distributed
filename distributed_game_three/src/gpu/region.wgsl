// The brightness of the region that a pixel belongs to is `x` times its own plus `y`: a
// filter that is guided by the frame itself (He, Sun and Tang 2010), so that a region
// ends at its edge. The first pass finds the two numbers, the second one smooths them.
const AROUND=4;
fn effect(uv:vec2<f32>)->vec4<f32> {
    let size=vec2<i32>(textureDimensions(input_texture));
    let p=vec2<i32>(uv*vec2<f32>(size));
    var sum=vec2(0.);
    for(var x=-AROUND;x<=AROUND;x++) {
        for(var y=-AROUND;y<=AROUND;y++) {
            sum+=textureLoad(input_texture,clamp(p+vec2(x,y),vec2(0),size-1),0).xy;
        }
    }
    let mean=sum/f32((2*AROUND+1)*(2*AROUND+1));
    if params[0].x>0. {return vec4(mean,0.,1.);}
    // What varies by much more than half a stop is an edge.
    let vary=max(mean.y-mean.x*mean.x,0.);
    let own=vary/(vary+.25);
    return vec4(own,mean.x*(1.-own),0.,1.);
}

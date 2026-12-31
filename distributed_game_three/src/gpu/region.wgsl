// The brightness of the region that a pixel belongs to is `x` times its own plus `y`: a
// filter that is guided by the frame itself (He, Sun and Tang 2010), so that a region
// ends at its edge. The first pass finds the two numbers, the second one smooths them.
fn effect(uv:vec2<f32>)->vec4<f32> {
    let size=vec2<f32>(textureDimensions(input_texture));
    let p=(floor(uv*size)+.5)/size;
    // A sample halfway between two texel centres averages the pair equally.
    // These five taps per axis retain the original 9x9 box, including its
    // repeated samples at the edge, with only 25 filtered reads.
    let offsets=array(-3.5,-1.5,0.,1.5,3.5);
    var sum=vec2(0.);
    for(var x=0;x<5;x++) {
        for(var y=0;y<5;y++) {
            let weight=select(2.,1.,x==2)*select(2.,1.,y==2);
            let at=p+vec2(offsets[x],offsets[y])/size;
            sum+=weight*textureSampleLevel(input_texture,input_sampler,at,0.).xy;
        }
    }
    let mean=sum/81.;
    if params[0].x>0. {return vec4(mean,0.,1.);}
    // What varies by much more than half a stop is an edge.
    let vary=max(mean.y-mean.x*mean.x,0.);
    let own=vary/(vary+.25);
    return vec4(own,mean.x*(1.-own),0.,1.);
}

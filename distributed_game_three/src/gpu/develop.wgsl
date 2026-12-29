// The frame as it is shown.
@group(1) @binding(0) var glowing:texture_2d<f32>;
@group(1) @binding(1) var between:sampler;
@group(1) @binding(2) var regions:texture_2d<f32>;
@group(1) @binding(3) var smoothly:sampler;

// Brighter light than this rolls off towards white, each colour by itself, as on
// film: what glows orange gets yellow and then white.
const SHOULDER=.75;
// So many stops lighter gets what is dark, at most.
const LIFT=.8;

fn rolled_off(color:vec3<f32>)->vec3<f32> {
    let rest=1.-SHOULDER;
    let over=max(color-SHOULDER,vec3(0.));
    return min(color,vec3(SHOULDER))+rest*over/(over+rest);
}
// An eye sees into the shade beside a sunlit place: a dark region gets lighter as a whole
// and keeps its contrast. A night stays dark.
fn into_shade(color:vec3<f32>,uv:vec2<f32>)->f32 {
    let stops=log2(max(dot(color,vec3(.2126,.7152,.0722)),.002));
    let region=textureSampleLevel(regions,smoothly,uv,0.).xy;
    let base=region.x*stops+region.y;
    return exp2(LIFT*smoothstep(-5.6,-3.6,base)*(1.-smoothstep(-3.2,-1.2,base)));
}
// How much farther away a surface is by the pixel, on the side where it changes
// less.
fn leaning(p:vec2<i32>,away:f32,step:vec2<i32>)->f32 {
    let a=textureLoad(history_texture,p+step,0).y-away;
    let b=away-textureLoad(history_texture,p-step,0).y;
    return select(b,a,abs(a)<abs(b));
}
fn effect(uv:vec2<f32>)->vec4<f32> {
    let size=vec2<i32>(textureDimensions(input_texture));
    let p=vec2<i32>(uv*vec2<f32>(size));
    let color=max(textureLoad(input_texture,p,0),vec4(0.));
    // Occlusion is blurred over the pattern of its samples, along a surface but not
    // across edges. What has no plane takes it from beside, and a pixel at the edge
    // of something closer shows some of that as well.
    let away=textureLoad(history_texture,p,0).y;
    let lean=vec2(leaning(p,away,vec2(1,0)),leaning(p,away,vec2(0,1)));
    var sum=0.; var weight=0.; var relief=0.;
    var planes=0.;
    for(var x=-2;x<2;x++) {
        for(var y=-2;y<2;y++) {
            let there=textureLoad(history_texture,clamp(p+vec2(x,y),vec2(0),size-1),0).xy;
            relief=max(relief,abs(there.y-away));
            planes+=select(0.,1.,there.x>0.);
            let edge=abs(x)<2 && abs(y)<2 && there.y<away;
            let off=abs(there.y-away-dot(lean,vec2(f32(x),f32(y))));
            let w=max(1.-off/(.012*away+.02),select(.001,.5,edge))*select(.01,1.,there.x>0.);
            sum+=abs(there.x)*w; weight+=w;
        }
    }
    // Close fibres break up the plane without forming a corner. With only
    // one reliable depth sample its darkness spreads across all 4 x 4 pixels.
    // At portrait distance a tuft may stand several centimetres off its
    // skin. Trust that depth change when multiple planes support it.
    // Preserve the edge response farther from the lens.
    let reliable=smoothstep(3.,12.,weight);
    let layers=smoothstep(1.,5.,planes);
    let edge=smoothstep(.034,.068,relief)*max(layers,smoothstep(1.15,2.15,away));
    let confidence=max(reliable,max(edge,smoothstep(2.5,4.,away)));
    // An opaque shader can use the spare range of the float target to
    // return light scattered inside a material. A sample with alpha at
    // or below one retains the full obscurance and its original opacity.
    let scatter=clamp(color.a-1.,0.,1.);
    let open=mix(1.,sum/weight,confidence*(1.-scatter));
    // What is pale lights its own corners (Jimenez et al. 2016). In good light a
    // surface looks brighter than it is.
    let bright=.6*min(color.rgb,vec3(1.));
    let lit=max(vec3(open),((open*(2.0404*bright-.3324)-4.7951*bright+.6417)*open+2.7552*bright+.6903)*open);
    // The sun reaches into a corner. Only the light from all around does not.
    let sunny=smoothstep(.9,2.,max(color.r,max(color.g,color.b)));
    let glow=textureSampleLevel(glowing,between,uv,0.).rgb;
    return vec4(rolled_off(color.rgb*mix(lit,vec3(1.),.6*sunny)*into_shade(color.rgb,uv)+glow),min(1.,color.a));
}

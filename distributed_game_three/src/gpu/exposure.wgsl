// The frame as it is shown.
@group(1) @binding(0) var glowing:texture_2d<f32>;
@group(1) @binding(1) var between:sampler;
@group(1) @binding(2) var regions:texture_2d<f32>;
@group(1) @binding(3) var smoothly:sampler;

// An eye sees into the shade beside a sunlit place: a dark region gets lighter as a whole
// and keeps its contrast. A night stays dark.
fn exposure(color:vec3<f32>,uv:vec2<f32>)->vec4<f32> {
    let stops=log2(max(dot(color,vec3(.2126,.7152,.0722)),.002));
    let region=textureSampleLevel(regions,smoothly,uv,0.).xy;
    let base=region.x*stops+region.y;
    let lift=exp2(LIFT*smoothstep(-5.6,-3.6,base)*(1.-smoothstep(-3.2,-1.2,base)));
    var glow=vec3(0.);
    if params[0].z>0. {glow=textureSampleLevel(glowing,between,uv,0.).rgb;}
    return vec4(glow,lift);
}

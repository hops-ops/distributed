// The frame as it is shown.

// Brighter light than this rolls off towards white, each colour by itself, as on
// film: what glows orange gets yellow and then white.
const SHOULDER=.75;

fn rolled_off(color:vec3<f32>)->vec3<f32> {
    let rest=1.-SHOULDER;
    let over=max(color-SHOULDER,vec3(0.));
    return min(color,vec3(SHOULDER))+rest*over/(over+rest);
}
fn effect(uv:vec2<f32>)->vec4<f32> {
    let size=vec2<i32>(textureDimensions(input_texture));
    let p=vec2<i32>(uv*vec2<f32>(size));
    let color=max(textureLoad(input_texture,p,0),vec4(0.));
    // Occlusion is blurred over the pattern of its samples, not across edges. What
    // has no plane takes it from beside, and a pixel at the edge of something
    // closer shows some of that as well.
    let away=textureLoad(history_texture,p,0).y;
    var sum=0.; var weight=0.;
    for(var x=-2;x<2;x++) {
        for(var y=-2;y<2;y++) {
            let there=textureLoad(history_texture,clamp(p+vec2(x,y),vec2(0),size-1),0).xy;
            let edge=abs(x)<2 && abs(y)<2 && there.y<away;
            let w=max(1.-abs(there.y-away)/(.012*away+.02),select(.001,.5,edge))*select(.01,1.,there.x>0.);
            sum+=abs(there.x)*w; weight+=w;
        }
    }
    // The sun reaches into a corner. Only the light from all around does not.
    let sunny=smoothstep(.45,1.1,max(color.r,max(color.g,color.b)));
    return vec4(rolled_off(color.rgb*mix(sum/weight,1.,.6*sunny)),color.a);
}

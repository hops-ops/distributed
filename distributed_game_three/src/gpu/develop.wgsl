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
fn effect(uv:vec2<f32>)->vec4<f32> {
    let at=vec2<i32>(uv*vec2<f32>(textureDimensions(input_texture)));
    let color=max(textureLoad(input_texture,at,0),vec4(0.));
    let inspect=i32(params[0].x);
    let size=vec2<i32>(textureDimensions(history_texture));
    let p=clamp(vec2<i32>(uv*vec2<f32>(size)),vec2(0),size-1);
    if inspect==7 {return vec4(vec3(abs(textureLoad(history_texture,p,0).r)),1.);}
    if inspect==8 {return vec4(rolled_off(textureSampleLevel(glowing,between,uv,0.).rgb),1.);}
    if inspect==9 {return vec4(vec3((into_shade(color.rgb,uv)-1.)*1.35),1.);}
    if inspect>0 {return vec4(color.rgb,1.);}
    var lit=color.rgb;
    if params[0].y>0. {lit*=contact_light(history_texture,p,color);}
    var glow=vec3(0.);
    if params[0].z>0. {glow=textureSampleLevel(glowing,between,uv,0.).rgb;}
    return vec4(rolled_off(lit*into_shade(color.rgb,uv)+glow),min(1.,color.a));
}

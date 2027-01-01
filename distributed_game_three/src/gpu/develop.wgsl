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
// Scene-linear HDR is developed once. Preserve hue through the lower and
// middle range, then roll intense colours towards white at the shoulder.
fn filmic_curve(x:vec3<f32>)->vec3<f32> {
    let c=max(x,vec3(0.))*.68;
    return clamp(c*(2.51*c+.10)/(c*(2.51*c+.59)+.14),vec3(0.),vec3(1.));
}
fn develop_linear(radiance:vec3<f32>)->vec3<f32> {
    let y=max(dot(radiance,vec3(.2126,.7152,.0722)),.0001);
    let perceptual=filmic_curve(vec3(y));
    let channels=filmic_curve(radiance);
    let mapped=mix(radiance*perceptual/y,channels,.34+.66*smoothstep(.6,2.8,y));
    // The gentle print colour balance is applied at the display boundary.
    let c=clamp(mapped,vec3(0.),vec3(1.));
    let encoded=select(12.92*c,1.055*pow(c,vec3(1./2.4))-.055,c>vec3(.0031308));
    let l=dot(encoded,vec3(.2126,.7152,.0722));
    let weight=l*(1.-l);
    let contrast=l+.65*weight*(l-.465);
    let balance=mix(vec3(-.007,.001,.010),vec3(.019,.005,-.016),smoothstep(.24,.76,l));
    return clamp(vec3(contrast)+.90*(encoded-vec3(l))+4.*weight*balance,vec3(0.),vec3(1.));
}
fn detail_tap(at:vec2<i32>,last:vec2<i32>)->vec3<f32> {
    return textureLoad(input_texture,clamp(at,vec2(0),last),0).rgb;
}
// Restore detail after accumulation, so the correction never enters history.
// Scale all channels together and stay within current luminance extrema.
fn detail(color:vec3<f32>,at:vec2<i32>,gain:f32,coverage:f32)->vec3<f32> {
    let last=vec2<i32>(textureDimensions(input_texture))-1;
    let n=detail_tap(at+vec2( 0,-1),last);
    let s=detail_tap(at+vec2( 0, 1),last);
    let e=detail_tap(at+vec2( 1, 0),last);
    let w=detail_tap(at+vec2(-1, 0),last);
    let mean=.25*(n+s+e+w);
    let luma=vec3(.2126,.7152,.0722);
    let y=dot(color,luma);
    let lo=min(y,min(min(dot(n,luma),dot(s,luma)),min(dot(e,luma),dot(w,luma))));
    let hi=max(y,max(max(dot(n,luma),dot(s,luma)),max(dot(e,luma),dot(w,luma))));
    let contrast=(hi-lo)/(hi+lo+.02);
    let strength=gain*(1.-smoothstep(.2,.92,contrast)*.75);
    let delta=clamp((y-dot(mean,luma))*strength,lo-y,hi-y);
    let sharpened=color*(1.+clamp(delta/(y+.015),-.32,.32));
    // A freshly exposed pixel has only one jittered sample. Fade from
    // spatial smoothing to normal detail as the previous occluder clears.
    let fresh=select(smoothstep(0.,.4,coverage),0.,coverage>.5);
    return mix(sharpened,mix(color,mean,.65),fresh);
}
fn effect(uv:vec2<f32>)->vec4<f32> {
    let at=vec2<i32>(uv*vec2<f32>(textureDimensions(input_texture)));
    let color=max(textureLoad(input_texture,at,0),vec4(0.));
    let inspect=i32(params[0].x);
    let size=vec2<i32>(textureDimensions(history_texture));
    let p=clamp(vec2<i32>(uv*vec2<f32>(size)),vec2(0),size-1);
    if inspect==7 {return vec4(vec3(abs(textureLoad(history_texture,p,0).r)),1.);}
    if inspect>0 && inspect!=8 && inspect!=9 {return vec4(color.rgb,1.);}
    let light=exposure(color.rgb,uv);
    if inspect==8 {return vec4(rolled_off(light.rgb),1.);}
    if inspect==9 {return vec4(vec3((light.w-1.)*1.35),1.);}
    var lit=color.rgb;
    if params[0].w>0. {
        let pixel=clamp(vec2<i32>((uv+params[1].xy)*vec2<f32>(size)),vec2(0),size-1);
        lit=detail(lit,at,params[0].w,textureLoad(history_texture,pixel,0).x);
    }
    if params[0].y>0. {lit*=contact_light(history_texture,p,color);}
    let exposed=lit*light.w+light.rgb;
    // The cinematic image already includes the sky behind every cutout.
    // Keep strand coverage and material guides inside the lighting passes.
    // A saved frame must not apply that coverage again as transparency.
    if params[1].z>0. {return vec4(develop_linear(exposed*params[1].w),1.);}
    return vec4(rolled_off(exposed),min(1.,color.a));
}

// How much of the light around reaches a place, seen from the depth of the
// frame: scalable ambient obscurance (McGuire, Mara and Luebke 2012).
@group(1) @binding(0) var frame_depth:texture_depth_multisampled_2d;

const TAPS=12;
// How far a thing keeps the light off (m), on the screen at most so many pixels.
const REACH=.55;
const WIDEST=88.;

fn occlusion_away(p:vec2<i32>)->f32 {
    let last=vec2<i32>(textureDimensions(frame_depth))-1;
    let d=textureLoad(frame_depth,clamp(p,vec2(0),last),0);
    let near=params[0].z; let far=params[0].w;
    return near*far/(far-d*(far-near));
}
// A place in front of the camera: right, up, and away from it.
fn occlusion_place(p:vec2<i32>)->vec3<f32> {
    let size=vec2<f32>(textureDimensions(frame_depth));
    let at=((vec2<f32>(p)+.5)/size*2.-1.)*vec2(1.,-1.);
    let z=occlusion_away(p);
    return vec3(at*params[0].xy*z,z);
}
// The way along a surface to the next pixel, on the side that is not behind an
// edge.
fn occlusion_along(here:vec3<f32>,p:vec2<i32>,step:vec2<i32>)->vec3<f32> {
    let a=occlusion_place(p+step)-here;
    let b=here-occlusion_place(p-step);
    return select(b,a,abs(a.z)<abs(b.z));
}
fn effect(uv:vec2<f32>)->vec4<f32> {
    let size=vec2<f32>(textureDimensions(frame_depth));
    let p=vec2<i32>(uv*size);
    let here=occlusion_place(p);
    let haze=params[1].xy;
    if here.z>haze.y {return vec4(1.,here.z,0.,1.);}
    var n=normalize(cross(occlusion_along(here,p,vec2(1,0)),occlusion_along(here,p,vec2(0,1))));
    n*=-sign(dot(n,here));
    let pixel=2.*params[0].y*here.z/size.y;
    let wide=min(REACH/pixel,WIDEST);
    let reach=wide*pixel;
    // Every pixel of a block of 4 x 4 looks another way. The blur joins them.
    let turn=f32(((p.x&3)*5+(p.y&3)*11+(p.x&3)*(p.y&3)*3)&15)*.392699;
    var dark=0.;
    for(var i=0;i<TAPS;i++) {
        let share=(f32(i)+.5)/f32(TAPS);
        let angle=turn+f32(i)*2.399963;
        let v=occlusion_place(p+vec2<i32>(round(vec2(cos(angle),sin(angle))*share*wide)))-here;
        let far=dot(v,v);
        let fall=max(reach*reach-far,0.)/(reach*reach);
        // Flat ground is not dark, as coarse as its depth may be.
        dark+=fall*fall*fall*max(dot(v,n)-.004-.0016*here.z,0.)*reach/(far+.0004);
    }
    let open=max(1.-params[1].z*dark/f32(TAPS),0.);
    return vec4(mix(open,1.,smoothstep(haze.x,haze.y,here.z)),here.z,0.,1.);
}

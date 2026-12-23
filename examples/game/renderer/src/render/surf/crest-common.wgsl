struct Crest {
    center:vec4<f32>, // shore anchor, profile half-width
    shore:vec4<f32>, // uphill direction, half-length, instantaneous height
    stage:vec4<f32>, // cross-shore travel, curl, foam, phase
    life:vec4<f32>, // opacity, seed, period, maximum height
    water:vec4<f32>, // local spectral heave, cross and along slope
};
@group(1) @binding(1) var<storage,read> crests:array<Crest>;
fn surf_hash(p:vec2<f32>)->f32{
    var q=fract(p.xyx*vec3(.1031,.1030,.0973));q+=dot(q,q.yzx+33.33);return fract((q.x+q.y)*q.z);
}
fn surf_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(mix(surf_hash(i),surf_hash(i+vec2(1.,0.)),h.x),mix(surf_hash(i+vec2(0.,1.)),surf_hash(i+vec2(1.)),h.x),h.y);
}
// The control points and Catmull-Rom interpolation mirror BreakerState.
fn profile(u:f32,c:f32)->vec2<f32>{
    let control=array<vec2<f32>,9>(vec2(-1.,0.),vec2(-.65,.08),vec2(-.34,.58),vec2(0.,1.),vec2(.18+.24*c,.88-.12*c),vec2(.35+.27*c,.46),vec2(.38-.08*c,.10),vec2(.73,.03),vec2(1.,0.));
    let p=clamp(u,0.,1.)*8.;let i=min(7,i32(floor(p)));let t=p-f32(i);
    let a=control[max(0,i-1)];let b=control[i];let d=control[i+1];let e=control[min(8,i+2)];
    return .5*(2.*b+(-a+d)*t+(2.*a-5.*b+4.*d-e)*t*t+(-a+3.*b-3.*d+e)*t*t*t);
}
fn crest_pos(w:Crest,uv:vec2<f32>)->vec3<f32>{
    let along=uv.x*2.-1.;
    let fade=1.-smoothstep(.58,1.,abs(along));
    let detail=.88+.12*sin(along*6.3+w.life.y*6.283)+.07*sin(along*15.7+w.stage.w*2.5);
    let p=profile(uv.y,w.stage.y*fade);
    let cross=w.stage.x+p.x*w.center.w+sin(along*3.7+w.life.y*6.28)*w.center.w*.14;
    let pos=w.center.xz+w.shore.xy*cross+vec2(-w.shore.y,w.shore.x)*along*w.shore.z;
    let tangent=clamp(w.water.y*(cross-w.stage.x)+w.water.z*along*w.shore.z,-.12,.12);
    let y=w.center.y+w.water.x+tangent+max(0.,p.y)*w.shore.w*fade*detail+.011;
    return vec3(pos.x,y,pos.y);
}

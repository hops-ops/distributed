// What a camera makes of the light that reaches it (still.rs): the frames of a still picture
// were added up, with their number in alpha.
//
// `shoulder`, `curve`, `random`, `grain` and the sharpening are adapted from the
// PortraitCameraPlugin of threepipe (https://github.com/repalash/threepipe), Copyright 2023
// Palash Bansal, Apache License 2.0, see vesper/THIRD_PARTY_LICENSES.md. Changed: WGSL in place
// of GLSL, the average of frames as input, less contrast and colour, and corners that get
// less light.
const LUMA=vec3(.2126,.7152,.0722);
const CONTRAST=1.22;
const SATURATION=1.;
const TOE=.006;
fn shoulder(x:f32)->f32{
    let t=(x-.45)/.55;
    return select(.45+.55*t*(1.+t/41.6)/(1.+t),x,x<=.45);
}
// Contrast around middle grey, half on the channels and half on the brightness, which keeps
// the colour of skin where photographs have it. Then a toe and a shoulder.
fn curve(color:vec3<f32>)->vec3<f32>{
    let c=max(color,vec3(1e-6));
    let l=dot(c,LUMA);
    var k=.5*.18*pow(c/.18,vec3(CONTRAST))+.5*c*.18*pow(l/.18,CONTRAST)/l;
    let y=max(dot(k,LUMA),1e-6);
    k=max(mix(vec3(y),k,SATURATION),vec3(0.));
    return y/(y+TOE)*(.35*vec3(shoulder(k.x),shoulder(k.y),shoulder(k.z))+.65*k*shoulder(y)/y);
}
fn encode(c:vec3<f32>)->vec3<f32>{
    return select(1.055*pow(max(c,vec3(0.)),vec3(1./2.4))-.055,12.92*c,c<=vec3(.0031308));
}
fn picture(p:vec2<i32>)->vec3<f32>{
    let size=vec2<i32>(textureDimensions(input_texture));
    let sum=textureLoad(input_texture,clamp(p,vec2(0),size-1),0);
    let q=(vec2<f32>(p)+.5)/vec2<f32>(size)-.5;
    return encode(curve(sum.rgb/max(sum.a,1.)*params[0].x*(1.-params[0].y*dot(q,q))));
}
// pcg3d of Jarzynski and Olano, Hash Functions for GPU Rendering, 2020.
fn random(p:vec2<i32>)->f32{
    var v=vec3<u32>(vec2<u32>(p+64),7u)*1664525u+1013904223u;
    v.x+=v.y*v.z; v.y+=v.z*v.x; v.z+=v.x*v.y; v^=v>>vec3(16u); v.x+=v.y*v.z;
    return f32(v.x>>8u)/8388608.-1.;
}
fn effect(uv:vec2<f32>)->vec4<f32>{
    let p=vec2<i32>(uv*vec2<f32>(textureDimensions(input_texture)));
    var c=picture(p);
    let sharp=params[0].z;
    let grain=params[0].w;
    let y=dot(c,LUMA);
    if sharp>0. {
        // Of the brightness alone, over about a pixel.
        var around=0.;
        var all=0.;
        for(var j=-1;j<=1;j++) {for(var i=-1;i<=1;i++) {
            let w=pow(.539,f32(i*i+j*j));
            around+=w*dot(picture(p+vec2(i,j)),LUMA);
            all+=w;
        }}
        c*=max(0.,1.+sharp*(y-around/all)/max(y,.02));
    }
    if grain>0. {
        // As large as a pixel and a bit: a sensor's own filter has gone over it.
        var n=0.;
        var weight=array(.62,.24,.1);
        for(var j=-1;j<=1;j++) {for(var i=-1;i<=1;i++) {
            n+=random(p+vec2(i,j))*weight[i*i+j*j];
        }}
        c+=grain*mix(1.,.6,y)*n;
    }
    return vec4(c,1.);
}

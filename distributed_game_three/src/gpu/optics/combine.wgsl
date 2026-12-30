@group(1) @binding(0) var bounce_map:texture_2d<f32>;
@group(1) @binding(2) var gloss_map:texture_2d<f32>;
@group(1) @binding(4) var air_map:texture_2d<f32>;
@group(1) @binding(6) var contacts:texture_2d<f32>;

// Reconstruct all enabled terms with the same edge weights. Each source
// pixel has a full-resolution normal and distance. Never filter through a
// silhouette just because foreground and background project into one block.
fn effect(uv:vec2<f32>)->vec4<f32> {
    let p=pixel(uv);
    let source=textureLoad(input_texture,p,0);
    let s=textureLoad(history_texture,p,0);
    let inspect=i32(params[4].w);
    if inspect==1 {return vec4(vec3(log2(s.w+1.)/log2(params[11].w+1.)),1.);}
    if inspect==2 {return vec4(s.xyz*.5+.5,1.);}
    // A sky pixel still sees scattered light. It cannot receive bounce
    // or specular light from a surface in a neighbouring sample.
    let receiver=dot(s.xyz,s.xyz)>.5 && s.w<params[11].w;
    let size=ceil(params[1].xy/params[10].w);
    let u=uv*size-.5;
    let base=vec2<i32>(floor(u));
    let blend=fract(u);
    var sum=0.;
    var diffuse=vec3(0.);
    var reflected=vec4(0.);
    var air=vec4(0.);
    for(var i=0;i<4;i++) {
        let step=vec2(i&1,i>>1);
        let at=clamp(base+step,vec2(0),vec2<i32>(size)-1);
        let other=textureLoad(history_texture,pixel((vec2<f32>(at)+.5)/size),0);
        let planar=select(1.,max(0.,dot(other.xyz,s.xyz)),dot(s.xyz,s.xyz)>.5);
        let w=select(1.-blend,blend,step==vec2(1));
        let delta=(other.w-s.w)/(.08+.036*s.w);
        let weight=w.x*w.y*(.08+.92*planar*planar)/(1.+delta*delta);
        sum+=weight;
        if receiver && params[10].x>0. {
            let d=textureLoad(bounce_map,at,0);
            diffuse+=weight*d.rgb*d.a;
        }
        if receiver && params[10].y>0. {
            let r=textureLoad(gloss_map,at,0);
            reflected+=weight*vec4(r.rgb*r.w,r.w);
        }
        if params[10].z>0. {air+=weight*textureLoad(air_map,at,0);}
    }
    let confidence=1./max(.1,sum);
    diffuse*=confidence;
    reflected*=confidence;
    air*=confidence;
    // Alpha above one encodes fibre scatter in the scene. Preserve it for
    // the photographic pass and keep glossy wetness off those surfaces.
    let scatter=clamp(source.a-1.,0.,1.);
    if inspect==3 || inspect==6 {return vec4(diffuse*2.,1.);}
    if inspect==4 {return vec4(reflected.rgb*(1.-scatter)*4.,1.);}
    // Map the large range of in-scattering from night mist to moon shafts.
    if inspect==5 {return vec4(sqrt(max(air.rgb*9.,vec3(0.))),1.);}
    let tint=min(vec3(1.),sqrt(max(source.rgb,vec3(0.))));
    let indirect=diffuse*(.043+.19*tint);
    let reflection=(reflected.rgb-source.rgb*reflected.w)*(1.-scatter);
    var lit=max(vec3(0.),source.rgb+indirect+reflection);
    // Apply contacts to the surface before the light along the view ray.
    if params[5].w>0. {lit*=contact_light(contacts,p,vec4(lit,source.a));}
    return vec4(lit*(1.-air.w*.42)+air.rgb,source.a);
}

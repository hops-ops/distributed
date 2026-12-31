// How much of the light around reaches a place, seen from the depth of the
// frame: scalable ambient obscurance (McGuire, Mara and Luebke 2012).
@group(1) @binding(0) var frame_depth:texture_depth_multisampled_2d;

const TAPS=12;
// How far a thing keeps the light off (m), on the screen at most so many pixels.
const REACH=.55;
const WIDEST=120.;
// (i + .5) / TAPS times the direction at i * 2.399963 radians.
// Rotate the entire spiral once per pixel instead of evaluating two
// trigonometric functions for each tap.
const SPIRAL=array<vec2<f32>,12>(
    vec2(0.0416666667,0.),
    vec2(-0.0921710904,0.0844363080),
    vec2(0.0182135973,-0.2075356419),
    vec2(0.1774614940,0.2314667635),
    vec2(-0.3692676170,-0.0653178921),
    vec2(0.3867208942,-0.2460008017),
    vec2(-0.1406182775,0.5230958591),
    vec2(-0.2880677824,-0.5546548050),
    vec2(0.6653530315,0.2429844741),
    vec2(-0.7317729407,0.3020670030),
    vec2(0.3708634250,-0.7925183405),
    vec2(0.2868160141,0.9144065572),
);

fn occlusion_away(p:vec2<i32>,last:vec2<i32>)->f32 {
    let d=textureLoad(frame_depth,clamp(p,vec2(0),last),0);
    let near=params[0].z; let far=params[0].w;
    // Keep sky pixels finite even when the lens has no far plane.
    return min(65000.,near*far/max(near,far*(1.-d)+near*d));
}
// Offset in view space from the current point. The ray and its change per
// screen pixel are constant across this pixel's entire gather.
fn occlusion_vector(ray:vec2<f32>,step:vec2<f32>,z:f32,here:f32)->vec3<f32> {
    let dz=z-here;
    return vec3(ray*dz+step*z,dz);
}
// The way along a surface to the next pixel, on the side where three in a row lie
// on one plane, and how far they miss it (m). On a plane 1/z is even.
fn occlusion_along(here:f32,ray:vec2<f32>,ray_step:vec2<f32>,p:vec2<i32>,step:vec2<i32>,last:vec2<i32>)->vec4<f32> {
    let a=occlusion_away(p+step,last); let b=occlusion_away(p-step,last);
    let c=vec2(occlusion_away(p+2*step,last),occlusion_away(p-2*step,last));
    let miss=abs(1./c-2./vec2(a,b)+1./here)*here*here;
    let forward=miss.x<miss.y;
    let side=select(-1.,1.,forward);
    let z=select(b,a,forward);
    return vec4(side*occlusion_vector(ray,ray_step*vec2<f32>(step)*side,z,here),select(miss.y,miss.x,forward));
}
fn effect(uv:vec2<f32>)->vec4<f32> {
    let dimensions=textureDimensions(frame_depth);
    let size=vec2<f32>(dimensions);
    let last=vec2<i32>(dimensions)-1;
    let p=vec2<i32>(uv*size);
    let z=occlusion_away(p,last);
    let haze=params[1].xy;
    if z>haze.y {return vec4(1.,z,0.,1.);}
    let ray=(((vec2<f32>(p)+.5)/size-params[2].xy)*2.-1.)*vec2(1.,-1.)*params[0].xy;
    let here=vec3(ray*z,z);
    let ray_step=2.*params[0].xy*vec2(1.,-1.)/size;
    let right=occlusion_along(z,ray,ray_step,p,vec2(1,0),last);
    let down=occlusion_along(z,ray,ray_step,p,vec2(0,1),last);
    var n=normalize(cross(right.xyz,down.xyz));
    n*=-sign(dot(n,here));
    let pixel=2.*params[0].y*z/size.y;
    let wide=min(REACH/pixel,WIDEST);
    let reach=wide*pixel;
    let reach2=reach*reach;
    let inv_reach2=1./reach2;
    let bias=.004+.0016*z;
    // Every pixel of a block of 4 x 4 looks another way. The blur joins them.
    let turn=f32(((p.x&3)*5+(p.y&3)*11+(p.x&3)*(p.y&3)*3)&15)*.392699;
    let c=cos(turn); let s=sin(turn);
    let rotation=mat2x2<f32>(c,s,-s,c);
    var dark=0.;
    for(var i=0;i<TAPS;i++) {
        let offset=round(rotation*SPIRAL[i]*wide);
        let there=occlusion_away(p+vec2<i32>(offset),last);
        let v=occlusion_vector(ray,offset*ray_step,there,z);
        let far=dot(v,v);
        let fall=max(reach2-far,0.)*inv_reach2;
        // How high it stands over the surface, not how close it is: a wall takes
        // half of the light from its own foot, and never all. Flat ground is not
        // dark, as coarse as its depth may be.
        dark+=fall*max(dot(v,n)-bias,0.)*inverseSqrt(far+1.e-6);
    }
    let open=mix(max(1.-params[1].z*dark/f32(TAPS),.001),1.,smoothstep(haze.x,haze.y,z));
    // What is as thin as a pixel, like the side of a small ledge, has no plane to
    // look from. It is marked with a minus.
    return vec4(select(-open,open,max(right.w,down.w)<pixel),z,0.,1.);
}

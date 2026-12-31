// Screen-space rays at half resolution. Keep the original MSAA depth for
// edge rejection when applying lighting to the full resolution image.
struct Params {
    clip: mat4x4f,
    inverse: mat4x4f,
    previous: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    lens: vec4f,
    house: array<vec4f,2>,
}
@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var scene: texture_depth_multisampled_2d;
@group(0) @binding(2) var color: texture_2d<f32>;
@group(0) @binding(3) var surface: texture_storage_2d<rgba16float,write>;
@group(0) @binding(4) var visibility: texture_storage_2d<rgba16float,write>;
@group(0) @binding(5) var radiance: texture_storage_2d<rgba16float,write>;
@group(0) @binding(6) var distance_out: texture_storage_2d<r32float,write>;

fn depth(p: vec2i) -> f32 {
    return textureLoad(scene,clamp(p,vec2i(0),vec2i(textureDimensions(scene))-1),0);
}
fn linear(d:f32) -> f32 {
    return u.lens.x*u.lens.y / max(u.lens.y-d*(u.lens.y-u.lens.x),.00001);
}
fn ndc(uv:vec2f) -> vec2f {return (uv-.5)*vec2f(2,-2);}
fn unproject(p:vec2i, d:f32) -> vec3f {
    let uv=(vec2f(p)+.5)/vec2f(textureDimensions(scene));
    let h=u.inverse*vec4f(ndc(uv),d,1.);
    return h.xyz/h.w;
}
fn world(p:vec2i) -> vec3f {return unproject(p,depth(p));}
fn along(p:vec2i, delta:vec2i, here:vec3f) -> vec3f {
    let a=world(p+delta)-here;
    let b=here-world(p-delta);
    return select(a,b,dot(b,b)<dot(a,a));
}
// How far a place lies out in the open, not in the house (climate.wgsl::indoors). In a
// room the sun throws no shadow behind each ledge, and no rain wets the floor.
fn outside(p:vec3f) -> f32 {
    let ground=u.house[0]; let roof=u.house[1];
    let wall=min(p.xz-ground.xy,ground.zw-p.xz);
    let size=ground.zw-ground.xy;
    let eaves=max(select(wall.x,wall.y,size.x>size.y),0.);
    let above=p.y-roof.x-max(roof.w,0.)*eaves;
    return 1.-roof.y*smoothstep(-.09,-.03,min(wall.x,wall.y))*(1.-smoothstep(0.,.06,above));
}
// Return screen position and hit distance. Reject large jumps behind a
// silhouette instead of treating the entire column behind it as solid.
fn march(start:vec3f, dir:vec3f, reach:f32, jitter:f32) -> vec3f {
    // Project the ray once. Clip coordinates are affine in travel.
    let origin=u.clip*vec4f(start,1.);
    let step=u.clip*vec4f(dir,0.);
    for(var i=0;i<12;i++) {
        let t=(f32(i)+.55+.45*jitter)/12.;
        let travel=.035+reach*t*t;
        let h=origin+step*travel;
        if h.w<=0. {break;}
        let uv=.5+vec2f(.5,-.5)*h.xy/h.w;
        if any(uv<vec2f(0)) || any(uv>=vec2f(1)) {break;}
        let z=linear(depth(vec2i(uv*vec2f(textureDimensions(scene)))));
        let gap=h.w-z;
        if gap>.012+.001*z && gap<.10+.12*travel {return vec3f(uv,travel);}
    }
    return vec3f(0);
}
fn gloss(n:vec3f) -> f32 {
    // The forward frame has no material buffer. Approximate a wet film
    // only on upward-facing surfaces, strongest after rain.
    return smoothstep(.68,.96,n.y)*mix(.12,1.,u.sun.w);
}
@compute @workgroup_size(8,8)
fn trace(@builtin(global_invocation_id) id:vec3u) {
    let size=textureDimensions(surface);
    if any(id.xy>=size) {return;}
    let p=vec2i(id.xy*2u);
    let d=depth(p);
    let z=linear(d);
    var n=vec3f(0,0,1);
    var light=1.;
    var rgb=vec3f(0);
    var hit=0.;
    if d>0. && d<1. && z<48. {
        let pos=unproject(p,d);
        let incident=normalize(pos-u.eye.xyz);
        let plane=cross(along(p,vec2i(0,1),pos),along(p,vec2i(1,0),pos));
        n=plane*inverseSqrt(max(dot(plane,plane),1e-18));
        if dot(n,incident)>0. {n=-n;}
        let jitter=fract(52.982*fract(dot(vec2f(p),vec2f(.06711056,.00583715))+u.eye.w*.618034));
        let angle=6.283185*jitter;
        let spread=vec3f(cos(angle),0,sin(angle));
        let start=pos+n*(.015+.0015*z);
        let open=outside(pos+.12*n)>0.;
        if open && u.sun.y>.02 && dot(n,u.sun.xyz)>.05 {
            let blocker=march(start,normalize(u.sun.xyz+.085*spread),1.8,jitter);
            light=select(1.,0.,blocker.z>0.);
        }
        if open && gloss(n)>.0 {
            let dir=normalize(reflect(incident,n)+spread*mix(.22,.055,u.sun.w));
            let bounce=march(start,dir,9.,jitter);
            if bounce.z>0. {
                let edge=min(bounce.xy,1.-bounce.xy);
                let sample=textureLoad(color,vec2i(bounce.xy*vec2f(textureDimensions(color))),0);
                rgb=clamp(sample.rgb,vec3f(0),vec3f(5))*smoothstep(0.,.08,min(edge.x,edge.y));
                hit=bounce.z;
            }
        }
    }
    textureStore(surface,id.xy,vec4f(n,min(z,65000.)));
    textureStore(visibility,id.xy,vec4f(light));
    textureStore(radiance,id.xy,vec4f(rgb,1.));
    textureStore(distance_out,id.xy,vec4f(hit));
}

@group(0) @binding(7) var normals:texture_2d<f32>;
@group(0) @binding(8) var resolved:texture_storage_2d<r32float,write>;
@group(0) @binding(9) var motion:texture_storage_2d<rg32float,write>;
@group(0) @binding(10) var rough:texture_storage_2d<r32float,write>;
@compute @workgroup_size(8,8)
fn guides(@builtin(global_invocation_id) id:vec3u) {
    let size=textureDimensions(normals);
    if any(id.xy>=size) {return;}
    let p=vec2i(id.xy*2u);
    let d=depth(p);
    let old=u.previous*vec4f(unproject(p,d),1.);
    let here=ndc((vec2f(p)+.5)/vec2f(textureDimensions(scene)));
    let delta=here-old.xy/max(old.w,.001);
    let n=textureLoad(normals,id.xy,0).xyz;
    textureStore(resolved,id.xy,vec4f(d));
    textureStore(motion,id.xy,vec4f(delta,0,0));
    textureStore(rough,id.xy,vec4f(mix(.64,.22,gloss(n))));
}

@group(0) @binding(11) var shadows:texture_2d<f32>;
@group(0) @binding(12) var reflections:texture_2d<f32>;
@vertex fn screen(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    return vec4f(array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[i],0,1);
}
@fragment fn combine(@builtin(position) pixel:vec4f) -> @location(0) vec4f {
    let p=vec2i(pixel.xy);
    let z=linear(depth(p));
    if z>=48. {return vec4f(0);}
    let here=world(p);
    let toward=normalize(u.eye.xyz-here);
    let open=outside(here+.12*toward);
    if open<=0. {return vec4f(0);}
    // Bilinear upsampling, rejecting neighbours across depth discontinuities.
    // The half-resolution samples sit on even full-resolution pixels.
    let coord=vec2f(p)*.5;
    let sunlight=.30*smoothstep(.02,.18,u.sun.y);
    let last=vec2i(textureDimensions(normals))-1;
    var sum=vec4f(0);
    var weights=0.;
    for(var i=0;i<4;i++) {
        let offset=vec2i(i&1,i>>1);
        let axes=1.-abs(fract(coord)-vec2f(offset));
        // Exactly aligned pixels only need the contributing neighbours.
        if axes.x*axes.y==0. {continue;}
        let q=min(p/2+offset,last);
        let guide=textureLoad(normals,q,0);
        let weight=axes.x*axes.y*(1.-smoothstep(.008,.04,abs(guide.w-z)/max(z,.1)));
        if weight==0. {continue;}
        let shade=(1.-clamp(textureLoad(shadows,q,0).r,0.,1.))*sunlight;
        let reflected=textureLoad(reflections,q,0).rgb*(.32*gloss(guide.xyz));
        sum+=vec4f(reflected,shade)*weight;
        weights+=weight;
    }
    return sum*(open*(1.-smoothstep(25.,48.,z))/max(weights,.35));
}

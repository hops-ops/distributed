// Read one retained pre-water color/depth snapshot per view. Both operands
// are linear, and WebGPU's clip depths run from zero to one.
fn viewport_read_color(at:vec2<f32>)->vec3<f32> {
    let size=vec2<i32>(textureDimensions(viewport_color));
    let xy=at*vec2<f32>(size)-0.5;
    let xy0=vec2<i32>(floor(xy));
    let f=fract(xy);
    let q=clamp(xy0,vec2(0),size-2);
    let a=textureLoad(viewport_color,q,0).rgb;
    let b=textureLoad(viewport_color,q+vec2(1,0),0).rgb;
    let c=textureLoad(viewport_color,q+vec2(0,1),0).rgb;
    let d=textureLoad(viewport_color,q+vec2(1),0).rgb;
    return mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
}
fn viewport_read_depth(at:vec2<f32>)->f32 {
    let size=vec2<i32>(textureDimensions(viewport_depth));
    let z=textureLoad(viewport_depth,clamp(vec2<i32>(at*vec2<f32>(size)),vec2(0),size-1),0).x;
    return u.projection[3][2]/(z+u.projection[2][2]);
}
fn water_screen(p:vec3<f32>)->vec2<f32> {
    let clip=u.projection*vec4(p,1.);
    return (clip.xy/clip.w)*vec2(.5,-.5)+.5;
}
fn water_edge(uv:vec2<f32>)->f32 {
    let edge=min(uv,1.-uv);
    return smoothstep(.005,.061,min(edge.x,edge.y));
}
// Estimate the intersection of the transmitted ray with the bed. A sample
// above the free surface belongs to a bank, a roof or an actor in front of
// the ray. Fall back to the undistorted sample there and at screen edges.
fn water_bed(v:vec3<f32>,ray:vec3<f32>,path:f32,at:vec2<f32>,gap:f32)->vec4<f32> {
    let end=v+(u.view*vec4(ray,0.)).xyz*min(path,1.65);
    let warped=water_screen(end);
    let d=viewport_read_depth(warped);
    let hit=end*(d/max(.01,-end.z));
    let below=dot(u.view[1].xyz,v-hit);
    let valid=smoothstep(.014,.083,below)*(1.-smoothstep(1.1,2.1,length(hit-end)))*water_edge(warped);
    let depth=max(0.,gap);
    let dist=min(path,length(hit-v));
    // Each filtered colour costs four loads. Only read both where the
    // projected hit blends into the original receiver.
    if valid==0. {return vec4(viewport_read_color(at),min(path,depth));}
    if valid==1. {return vec4(viewport_read_color(warped),dist);}
    let color=mix(viewport_read_color(at),viewport_read_color(warped),valid);
    // Preserve silhouettes around actors' submerged legs.
    return vec4(color,mix(min(path,depth),dist,valid));
}
// March a specular ray against opaque geometry, then bisect its crossing.
// Short, grazing and off-screen misses return the shared sky and cloud layer.
fn water_reflection(v:vec3<f32>,ray:vec3<f32>,sky:vec3<f32>,detail:f32)->vec3<f32> {
    if detail<.02 || ray.y<.012 {return sky;}
    let dir=(u.view*vec4(ray,0.)).xyz;
    var near=.026;
    var far=.102;
    for(var i=0;i<19;i++){
        let q=v+dir*far;
        let uv=water_screen(q);
        if q.z>-.12 || any(uv<vec2(0.)) || any(uv>vec2(1.)){break;}
        let gap=-q.z-viewport_read_depth(uv);
        if gap>0. {
            if gap>.19+far*.37 {break;}
            for(var j=0;j<4;j++){
                let mid=.5*(near+far);
                let p=v+dir*mid;
                if -p.z>viewport_read_depth(water_screen(p)) {far=mid;} else {near=mid;}
            }
            let point=v+dir*far;
            let pos=water_screen(point);
            let dz=-point.z-viewport_read_depth(pos);
            let confidence=(1.-smoothstep(.05,.22+far*.019,dz))*water_edge(pos)*
                smoothstep(.06,.24,far)*(1.-smoothstep(12.,24.,far))*smoothstep(.01,.12,ray.y);
            return mix(sky,viewport_read_color(pos),confidence*detail);
        }
        near=far;
        far=far*1.238+.087;
    }
    return sky;
}

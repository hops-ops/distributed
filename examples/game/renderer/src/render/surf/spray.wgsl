const SPRAY=42u;
fn drop(index:u32)->vec4<f32>{
    let w=crests[index/SPRAY];
    let n=f32(index%SPRAY);let key=vec2(n,w.life.y*331.);
    let r=vec3(surf_hash(key+13.),surf_hash(key+77.),surf_hash(key+217.));
    let launch=.48+.28*r.x;
    let age=(w.stage.w-launch)*w.life.z;
    let span=.22+.4*r.y;
    let fade=smoothstep(0.,.04,age)*(1.-smoothstep(span*.60,span,age))*w.life.x;
    let at=crest_pos(w,vec2(.05+.90*r.z,.62));
    let drift=w.shore.xy*(.62+w.life.w*1.1+r.y*.9)+climate.wind.xy*.15;
    let velocity=1.05+w.life.w*1.75+r.x*1.1;
    let h=velocity*max(0.,age)-4.905*age*age;
    let p=at+vec3(drift.x*age,h,drift.y*age);
    return vec4(p,fade);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let index=vertex_instance_index;
    let item=drop(index);
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let r=surf_hash(vec2(f32(index%SPRAY),89.));
    let radius=.018+r*r*.05;
    return item.xyz+radius*(right*uv.x+up*(2.*uv.y-1.)*(1.1+.5*r));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let item=drop(s.instance_index);
    let uv=vec2(s.uv.x,s.uv.y*2.-1.);
    let alpha=exp(-3.8*dot(uv,uv))*(1.-smoothstep(.7,1.,length(uv)))*item.w;
    let tint=mix(vec3(.42,.63,.75),vec3(.88,.98,.97),climate.sun.w);
    let level=crests[s.instance_index/SPRAY].center.y;
    return vec4(tint,alpha*.64*smoothstep(level-.06,level+.04,u.camera.y));
}

const SPRAY=84u;
// Fine drops shed from the lip first, followed by a softer impact fan.
// Both passes derive age from the same along-crest arrival, with no
// spectral/storage fetches in the fragment shader for the drop position.
fn parcel(w:Crest,index:u32)->vec4<f32>{
    let key=vec2(f32(index%SPRAY),w.life.y*331.);
    let strip=.075+.85*surf_hash(key+217.);
    let size=surf_hash(key+77.);
    let launch=.48+.30*surf_hash(key+13.);
    let age=(peel(w,strip*2.-1.)-launch)*w.life.z;
    return vec4(strip,size,age,launch);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let index=vertex_instance_index;
    let w=crests[index/SPRAY];
    let item=parcel(w,index);
    let age=item.z;
    let span=.18+.38*item.y;
    let falloff=1.-smoothstep(span*.6,span,age);
    let fade=falloff*smoothstep(0.,.043,age)*w.life.x;
    if fade<=.001 {return w.center.xyz;}
    let plume=smoothstep(.61,.77,item.w)*item.y;
    let at=crest_pos(w,vec2(item.x,.49+plume*.09));
    let drift=w.shore.xy*(.45+w.life.w*.82+item.y*.27)+climate.wind.xy*.11;
    let velocity=.82+w.life.w*1.50+item.y*.84;
    let h=velocity*age-4.905*age*age;
    let pos=at+vec3(drift.x*age,h,drift.y*age);
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let radius=(.018+.055*item.y*item.y+.34*plume)*fade*min(1.,.17+1.4*w.life.w);
    return pos+radius*(right*uv.x+up*(2.*uv.y-1.)*(1.18+.34*item.y));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let w=crests[s.instance_index/SPRAY];
    let item=parcel(w,s.instance_index);
    let uv=vec2(s.uv.x,s.uv.y*2.-1.);
    let r2=dot(uv,uv);
    let mist=smoothstep(.62,.77,item.w)*item.y;
    let alpha=exp(-3.8*r2)*(1.-smoothstep(.5,1.,r2))*mix(.74,.105,mist);
    let tint=mix(vec3(.10,.18,.23),vec3(.88,.98,.97),climate.sun.w);
    return thinned(vec4(tint,alpha*smoothstep(w.center.y-.06,w.center.y+.04,u.camera.y)),s);
}

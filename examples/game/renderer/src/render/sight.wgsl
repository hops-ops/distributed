// What a room hardly shows any more must not hide what stands behind it.
fn sight_fog(s:VertexOut)->f32{return 1.-smoothstep(0.,.1,present(s.position));}
// Whether this pixel shows what is behind a thing that goes out of sight.
fn faded(s:VertexOut)->bool{
    return fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))))<sight_fog(s);
}

// Occlude by the footprint of a whole object in a batched room, including
// its fire. The sight line ends just short of the player's chest. A high
// orbit can see over short objects. Walls retain a local cutaway instead.
fn sight_mask(site:vec2<f32>,radius:f32,s:VertexOut)->f32{return max(sight_fog(s),sight_cut(site,radius,s.view_position));}
fn sight_cut(site:vec2<f32>,radius:f32,v:vec3<f32>)->f32{
    if climate.edge.z<.25 {return 0.;}
    // A wall immediately in front of the orbit camera fills both sides
    // of the image even when the character has a clear sight line. Open
    // the full near plane before blending into the smaller shoulder cut.
    let near=clamp(climate.edge.z*.18,1.35,3.6);
    let foreground=1.-smoothstep(near,near+.84,-v.z);
    let size=mix(.91,1.68,clamp(-v.z*.11,0.,1.));
    // What is lower than the feet, like the steps that somebody came up, hides nothing
    // unless the eye is lower still.
    let low=min(climate.woods.z,u.camera.y);
    let above=smoothstep(low,low+.25,u.camera.y+dot(u.view[1].xyz,v));
    let cutaway=above*max(foreground,(1.-smoothstep(.68,1.,length(v.xy)/size))*smoothstep(.16,.88,climate.edge.z+v.z));
    if radius<.001 {return cutaway;}
    let center=(u.model*vec4(site.x,0.,site.y,1.)).xz;
    let to_site=center-u.camera.xz;
    let dir=-vec2(u.view[0].z,u.view[2].z);
    let flat=max(.01,length(dir));
    let along=dot(to_site,dir)/flat;
    let until=climate.edge.z*flat;
    let lateral=length(to_site-dir*(clamp(along,0.,until)/flat));
    let obstructs=1.-smoothstep(radius+.36,radius+.83,lateral);
    let behind=1.-smoothstep(until-.62,until-.04,along);
    let elevation=u.camera.y-u.view[1].z*max(0.,along)/flat;
    let over=1.-smoothstep(2.4+radius*3.,3.6+radius*3.,elevation);
    return max(cutaway,obstructs*behind*over);
}

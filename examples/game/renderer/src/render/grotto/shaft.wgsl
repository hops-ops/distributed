// Light in the dusty air of the shaft. A ray crosses the beam once, so what it
// gathers follows from how near it passes the axis.
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let eye=inward(u.camera.xyz-s.position)+s.local_position;
    let d=normalize(s.local_position-eye);
    let low=u.custom[1].x;
    let axis=normalize(vec3(.16,1.,-.07));
    let w=eye-vec3(u.custom[0].x,low,u.custom[0].y);
    let across=cross(d,axis);
    let sine=max(length(across),.08);
    let gap=abs(dot(w,across))/sine;
    // Where on the axis the ray passes it, and how far away that is.
    let b=dot(d,axis);
    let k=(dot(axis,w)-b*dot(d,w))/max(1.-b*b,.006);
    let near=axis*k-w;
    let along=dot(near,d);
    let wide=shaft_width(low+k*axis.y);
    let v=s.view_position;
    let solid=viewport_read_depth(water_screen(v))*length(v)/max(-v.z,.1);
    let seen=smoothstep(-wide,wide,solid-along)*smoothstep(-wide,wide,along);
    let rise=k*axis.y;
    let ends=smoothstep(-.1,.9,rise)*smoothstep(u.custom[1].y-low+.5,u.custom[1].y-low-3.,rise);
    let at=eye+near;
    let t=climate.field.x;
    let dust=.45+1.5*noise3(at*vec3(1.7,.8,1.7)-vec3(0.,t*.10,0.))*noise3(at*4.+vec3(t*.07,0.,0.));
    let light=exp(-gap*gap*2.4/(wide*wide))*wide*1.14/sine*ends*dust*seen;
    return palette_output(vec4(vec3(.55,.78,1.)*light*.24*u.custom[0].z,1.));
}

fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{
    let t=climate.field.x;
    let snow=climate.heat.x;
    let fall=mix(16.,1.6,snow);
    let wind=vec3(2.2,-fall,0.7);
    let box=vec3(40.,22.,40.);
    let drift=vec3(sin(t+p.z),0.,cos(t+p.x))*snow*.8;
    let offset=(fract((p-u.camera.xyz+vec3(2.2*t,-climate.edge.w,.7*t)+drift)/box+.5)-.5)*box;
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    return offset+right*uv.x*mix(.009,.042,snow)+(uv.y-.5)*mix(wind*.025,up*.084,snow);
}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let snow=climate.heat.x;
    let uv=vec2(s.uv.x,2.*s.uv.y-1.);
    let shape=max(0.,1.-dot(uv,uv));
    let dist=length(s.view_position);
    let density=smoothstep(s.color.x-.1,s.color.x+.1,climate.field.z+snow*.68);
    let alpha=density*shape*smoothstep(1.,4.,dist)*(1.-smoothstep(14.,21.,dist));
    return vec4(.84,.94,1.,alpha*mix(.53,.91,snow));
}

// Falling drops occupy a moving window onto an infinite periodic field.
// The centre is anchored to the world. The shutter streak is in the
// observer's frame, so it fans out from the actual direction of travel.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let id=f32(vertex_instance_index);
    let key=vec2(id,.915);
    let seed=vec3(spark(key),spark(key.yx+1.39),spark(key+3.91));
    let r=spark(key+13.41);
    let eye=u.camera.xyz;
    let fall=vec3(-2.91-.83*r,-6.23-3.6*r,-1.12+.37*r);
    let extent=27.;
    let local=(fract(seed+(fall*flight.clock.x-eye)/extent+.5)-.5)*extent;
    let slot=max(u32(flight.clock.z),1u)-1u;
    let climb=select(0.,flight.craft[slot].air.y,flight.clock.z>0.);
    let speed=vec3(flight.track.x,climb,-flight.track.y);
    let relative=fall-speed;
    let width=.0029+length(local)*.00068;
    let across=cross(local,relative);
    let right=across*inverseSqrt(max(.00001,dot(across,across)));
    let blur=(.0044+.0029*seed.z)*relative;
    return eye+local+p.y*blur+p.x*width*right;
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let d=s.position-u.camera.xyz;
    let dist=length(d);
    let near=select(.53,1.97,flight.clock.w>.5);
    let fade=smoothstep(near,near+.8,dist)*(1.-smoothstep(6.,13.,dist));
    let light=max(0.,dot(SUN,d)/max(.01,dist));
    let streak=exp(-2.2*s.uv1.y*s.uv1.y-3.*s.uv1.x*s.uv1.x);
    let energy=(.163+.069*light)*(1.-.5*flight.light.x);
    return vec4(vec3(.714,.857,.963)+GOLD*.12*light,energy*streak*fade*flight.track.w);
}

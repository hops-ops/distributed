const WATER_PARTICLES=384u;
fn camera_right()->vec3<f32>{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
fn camera_up()->vec3<f32>{return vec3(u.view[0].y,u.view[1].y,u.view[2].y);}
fn seed(i:u32,salt:f32)->f32{return water_hash(vec2(f32(i)+salt,salt*1.37));}
fn particle(i:u32)->vec4<f32>{
    let bubble=i>=WATER_PARTICLES-72u;
    let time=column.origin.z;
    let extent=16.;
    let world_eye=water_world(u.camera.xz);
    let base=vec2(seed(i,13.),seed(i,31.))*extent;
    let flow=column.flow.xy*time*.27;
    let drift=vec2(sin(time*.46+f32(i)*.73),cos(time*.38+f32(i)*2.67))*select(.12,.21,bubble);
    let local=(fract((base+flow+drift-world_eye)/extent+.5)-.5)*extent;
    let span=max(.08,min(7.,column.surface.x-column.surface.y-.03));
    let speed=select(.017+.023*seed(i,7.),.10+.18*seed(i,7.),bubble);
    let y=column.surface.x-.025-span*(1.-fract(seed(i,91.)+time*speed/span));
    let size=select(.009+.021*pow(seed(i,53.),2.),.012+.042*pow(seed(i,53.),1.5),bubble);
    return vec4(u.camera.xz+local,y,size).xzyw;
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let item=particle(vertex_instance_index);
    let bubble=vertex_instance_index>=WATER_PARTICLES-72u;
    let distance_to_eye=distance(item.xyz,u.camera.xyz);
    let size=item.w*(1.+smoothstep(2.,7.,distance_to_eye)*.38);
    return item.xyz+size*(camera_right()*uv.x+camera_up()*(uv.y*2.-1.)*select(.78,1.,bubble));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let i=s.instance_index;
    let bubble=i>=WATER_PARTICLES-72u;
    let p=vec2(s.uv.x,s.uv.y*2.-1.);
    let r=length(p);
    let d=length(s.view_position);
    let depth=max(0.,column.surface.x-s.position.y);
    let sunlight=water_light()*exp(-depth*.36);
    let near=smoothstep(.15,.5,d);
    let far=1.-smoothstep(4.6,7.8,d);
    let surface=smoothstep(.006,.10,depth);
    let optical=exp(-d*(.19+.26*(1.-column.surface.z)));
    let glare=exp(-18.*dot(p-vec2(-.37,.43),p-vec2(-.37,.43)));
    let ring=exp(-pow((r-.77)/.16,2.));
    let fleck=exp(-4.7*r*r)*(1.-smoothstep(.62,1.,r));
    let tint=mix(vec3(.48,.62,.72),vec3(.65,.91,.74),column.surface.w);
    let color=mix(tint*.66,tint*.55+vec3(.39+.38*glare),f32(bubble));
    let shape=select(fleck*.44*(.55+.45*seed(i,3.)),(.11*fleck+.68*ring+.39*glare)*(1.-smoothstep(.88,1.,r)),bubble);
    // Turbidity increases the amount of visible suspended material.
    let amount=select(.46+.54*(1.-column.surface.z),.58+.42*column.surface.z,bubble);
    let alpha=shape*amount*near*far*surface*optical*water_immersion()*sunlight;
    return palette_output(vec4(color,clamp(alpha,0.,.9)));
}

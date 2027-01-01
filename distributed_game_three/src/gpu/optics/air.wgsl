// Integrate only the part of the sightline inside a local volume, stopping
// at the actual surface. A closed roof blocks the sky probe overhead, yet
// directional light can reach the dust through a window or a broken wall.
fn room_segment(start:vec3<f32>,ray:vec3<f32>,distance:f32,bounds:vec4<f32>)->vec2<f32> {
    let lo=vec3(bounds.x,params[0].z,bounds.y);
    let hi=vec3(bounds.z,params[0].w,bounds.w);
    let parallel=abs(ray)<vec3(.000001);
    if any(parallel & ((start<lo) | (start>hi))) {return vec2(0.);}
    let inverse=1./select(ray,vec3(1.),parallel);
    let a=(lo-start)*inverse;
    let b=(hi-start)*inverse;
    let enter=select(min(a,b),vec3(0.),parallel);
    let leave=select(max(a,b),vec3(distance),parallel);
    let first=max(0.,max(enter.x,max(enter.y,enter.z)));
    let last=min(distance,min(leave.x,min(leave.y,leave.z)));
    return vec2(first,last);
}

fn local_scattering(start:vec3<f32>,ray:vec3<f32>,distance:f32,shadow:mat4x4<f32>,uv:vec2<f32>)->f32 {
    var room=room_segment(start,ray,distance,params[10]);
    let bounds=vec4(params[5].w,params[6].xyz);
    var front=room;
    if all(bounds.xy<bounds.zw) {
        let next=room_segment(start,ray,distance,bounds);
        if next.y>next.x {
            front=next;
            if room.y<=room.x {room=next;}
        }
    }
    // Integrate the union once. A ray can leave one wing, cross open air
    // and re-enter the other. Spend the same sample budget on the two
    // indoor sections and skip the outdoor gap entirely.
    let first=min(room.x,front.x);
    let split=min(room.y,front.y);
    let gap=max(0.,max(room.x,front.x)-split);
    let span=max(room.y,front.y)-first-gap;
    if span<.05 {return 0.;}
    // The atlas is in the same frame as moving casters. No extra survey
    // or cached door state is needed. Interleave samples across pixels.
    let taps=clamp(ceil(7.*span),8.,select(20.,32.,params[3].w>=3.));
    let ds=span/taps;
    let jitter=fract(52.9829189*fract(dot(uv*params[1].xy,vec2(.06711056,.00583715))));
    let offset=.31+.38*jitter;
    let origin=shadow*vec4(start+ray*(first+ds*offset),1.);
    let delta=shadow*vec4(ds*ray,0.);
    let jump=shadow*vec4(gap*ray,0.);
    var lit=0.;
    for(var i=0.;i<taps;i+=1.) {
        let at=origin+delta*i+select(vec4(0.),jump,(i+offset)*ds>=split-first);
        lit+=sunlight(at,.00009);
    }
    return (1.-exp(-params[2].w*span))*lit/taps;
}

fn effect(uv:vec2<f32>)->vec4<f32> {
    let density=params[6].w;
    if density<=0. {return vec4(0.);}
    let depth=textureLoad(history_texture,pixel(uv),0).w;
    let ray=world_vector(eye_ray(uv));
    let direction=unit(ray);
    let distance=min(length(ray)*depth,42.);
    let phase_cos=clamp(dot(direction,params[7].xyz),-1.,1.);
    // Henyey-Greenstein scattering with a finite forward lobe.
    let g=.57;
    let phase=(1.-g*g)*pow(max(.12,1.+g*g-2.*g*phase_cos),-1.5);
    let sun=params[8].rgb*(max(0.,params[7].w)*min(3.,phase)*.44);
    let steps=i32(select(5.,select(8.,14.,params[3].w>=3.),params[3].w>=2.));
    let step=distance/f32(steps);
    var light=vec3(0.);
    var through=1.;
    let start=params[2].xyz;
    // Only ascending rays pass through progressively thinner air.
    let constant_amount=1.-exp(-density*step);
    let falloff=exp(-step*max(0.,direction.y)*.085);
    var optical_depth=density*step*sqrt(falloff);
    // Project the origin and direction into the shadow atlas once. The
    // homogeneous position is linear along the entire atmospheric ray.
    let shadow_matrix=mat4x4<f32>(params[12],params[13],params[14],params[15]);
    let shadow_origin=shadow_matrix*vec4(start,1.);
    let shadow_step=shadow_matrix*vec4(step*direction,0.);
    for(var i=0;i<steps;i++) {
        let at=f32(i)+.5;
        let t=step*at;
        let world=start+t*direction;
        let probe=irradiance(world);
        var amount=constant_amount;
        if direction.y>0. {
            amount=1.-exp(-optical_depth);
            optical_depth*=falloff;
        }
        let direct=sun*sunlight(shadow_origin+at*shadow_step,.001)*probe.w;
        let ambient=params[11].rgb*probe.w*.22+min(vec3(1.5),probe.rgb)*.095;
        light+=through*amount*(ambient+direct);
        through*=1.-amount;
    }
    if params[2].w>0. && params[8].w>.5 && params[7].w>0. {
        let scatter=local_scattering(start,direction,distance,shadow_matrix,uv);
        light+=through*scatter*sun;
        through*=1.-scatter;
    }
    return vec4(light,1.-through);
}

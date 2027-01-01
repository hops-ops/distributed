@group(1) @binding(2) var sun_depth:texture_depth_2d;

fn sunlight(h:vec4<f32>)->f32 {
    if params[8].w<.5 {return 1.;}
    let ndc=h.xyz/h.w;
    let at=ndc.xy*vec2(.5,-.5)+.5;
    if any(at<=vec2(0.)) || any(at>=vec2(1.)) || ndc.z<0. || ndc.z>=1. {return 1.;}
    let size=vec2<i32>(textureDimensions(sun_depth));
    let p=vec2<i32>(at*vec2<f32>(size));
    let z=textureLoad(sun_depth,min(p,size-1),0);
    return mix(1.,smoothstep(-.001,.001,z-ndc.z+.00035),edge_weight(at));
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
        let direct=sun*sunlight(shadow_origin+at*shadow_step)*probe.w;
        let ambient=params[11].rgb*probe.w*.22+min(vec3(1.5),probe.rgb)*.095;
        light+=through*amount*(ambient+direct);
        through*=1.-amount;
    }
    return vec4(light,1.-through);
}

@group(1) @binding(2) var sun_depth:texture_depth_2d;

fn sunlight(world:vec3<f32>)->f32 {
    if params[8].w<.5 {return 1.;}
    let h=mat4x4<f32>(params[12],params[13],params[14],params[15])*vec4(world,1.);
    let ndc=h.xyz/h.w;
    let at=ndc.xy*vec2(.5,-.5)+.5;
    if any(at<=vec2(0.)) || any(at>=vec2(1.)) || ndc.z<0. || ndc.z>=1. {return 1.;}
    let size=vec2<i32>(textureDimensions(sun_depth));
    let p=vec2<i32>(at*vec2<f32>(size));
    let z=textureLoad(sun_depth,min(p,size-1),0);
    return mix(1.,smoothstep(-.001,.001,z-ndc.z+.00035),edge_weight(at));
}

fn effect(uv:vec2<f32>)->vec4<f32> {
    let depth=textureLoad(history_texture,pixel(uv),0).w;
    let ray=world_vector(eye_ray(uv));
    let direction=unit(ray);
    let distance=min(length(ray)*depth,42.);
    let phase_cos=clamp(dot(direction,params[7].xyz),-1.,1.);
    // Henyey-Greenstein scattering with a finite forward lobe.
    let g=.57;
    let phase=(1.-g*g)*pow(max(.12,1.+g*g-2.*g*phase_cos),-1.5);
    let sun=params[8].rgb*(max(0.,params[7].w)*min(3.,phase)*.44);
    let density=params[6].w;
    let steps=i32(select(5.,select(8.,14.,params[3].w>=3.),params[3].w>=2.));
    let step=distance/f32(steps);
    var light=vec3(0.);
    var through=1.;
    let start=params[2].xyz;
    // Only ascending rays pass through progressively thinner air.
    let constant_amount=1.-exp(-density*step);
    for(var i=0;i<steps;i++) {
        let t=step*(f32(i)+.5);
        let world=start+t*direction;
        let probe=irradiance(world);
        var amount=constant_amount;
        if direction.y>0. {
            let fog=density*exp(-t*direction.y*.085);
            amount=1.-exp(-fog*step);
        }
        let direct=sun*sunlight(world)*probe.w;
        let ambient=params[11].rgb*probe.w*.22+min(vec3(1.5),probe.rgb)*.095;
        light+=through*amount*(ambient+direct);
        through*=1.-amount;
    }
    return vec4(light,1.-through);
}

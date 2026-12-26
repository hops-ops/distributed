// The pit's unorm canvas takes display RGB. glTF PBR yields linear light.
// Undo the renderer's axial fog so the avatar can join the room's radial
// fog in display space, once, without bright silhouettes in the distance.
fn transform_output(value:vec4<f32>)->vec4<f32>{
    let p=fragment_surface.view_position;
    var linear=value.rgb;
    var haze=0.;
    if u.fog_params.x==1. {
        let near=u.fog_params.y;
        let far=u.fog_params.z;
        let axial=smoothstep(near,far,-p.z);
        haze=clamp((length(p)-near)/(far-near),0.,1.);
        if axial>=.99999 || haze>=1. {return vec4(u.fog_color.rgb,value.a);}
        linear=(linear-u.fog_color.rgb*axial)/(1.-axial);
    }
    // A peer crossing the camera must not block the controlled player.
    if u.custom[3].w<0. {
        let coverage=smoothstep(.19,.68,length(p));
        let pattern=fract(52.9829189*fract(dot(floor(fragment_surface.clip.xy),vec2(.06711056,.00583715))));
        if coverage<=pattern {discard;}
    }
    let depth=u.custom[3].z-fragment_surface.position.y;
    let wet=smoothstep(-.05,.05,depth)*step(.002,u.custom[2].w);
    let base=srgb_output(max(linear,vec3(0.)));
    let pigment=u.custom[6];
    var tint=pigment.rgb;
    if pigment.w==1. {
        // The iris is a disc in the eye atlas. Keep the sclera, pupil
        // and catchlight neutral.
        let r=length(fragment_surface.uv-vec2(.5));
        let iris=smoothstep(.064,.085,r)*(1.-smoothstep(.172,.21,r));
        tint=mix(vec3(1.),tint,iris*(1.-smoothstep(.7,.95,base.g)));
    }
    if pigment.w==3. {tint=mix(vec3(1.),tint,.74);}
    var color=base*tint;
    if pigment.w==2. || pigment.w==5. {
        // Use the groom's luminance to shade the selected pigment. Scaling
        // each channel of a dark source also amplified blue rim light.
        let luma=dot(base,vec3(.2126,.7152,.0722));
        let diffuse=tint*clamp(luma*4.95,.23,1.06)*select(1.,.62,pigment.w==5.);
        color=diffuse+(1.-diffuse)*smoothstep(.21,.91,luma)*.68;
    }
    if pigment.w==4. {
        // Luminous piping on the lift weave.
        color+=vec3(.05,.62,.77)*smoothstep(.29,.53,base.b);
    }
    let immersed=mix(color,vec3(.11,.45,.45),.21*wet);
    let hit=mix(immersed,vec3(.99,.82,.57),.75*u.custom[3].x);
    return vec4(mix(hit,u.fog_color.rgb,haze),value.a);
}

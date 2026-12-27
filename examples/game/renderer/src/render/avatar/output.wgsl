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
    // Positive cutaway distances belong to the local pilot.
    if u.custom[3].w>0. {
        let material=u.custom[7].x;
        if material<3. || material==10. || material==14. || (material>=4. && material<=7.) || length(p)<u.custom[3].w {discard;}
    }
    // A peer crossing the camera must not block the controlled player.
    if u.custom[3].w<0. {
        let coverage=smoothstep(.19,.68,length(p));
        let pattern=fract(52.9829189*fract(dot(floor(fragment_surface.clip.xy),vec2(.06711056,.00583715))));
        if coverage<=pattern {discard;}
    }
    let depth=u.custom[3].z-fragment_surface.position.y;
    let wet=smoothstep(-.05,.05,depth)*step(.002,u.custom[2].w);
    let kind=u.custom[7].x;
    if kind==4. || kind==5. {
        // Compress the grazing lobe before a narrow fiber becomes a
        // flashing white pixel against a much darker background.
        let limit=.15+vesper_luma(fragment_diffuse.rgb)*1.9;
        linear=linear/(1.+max(0.,vesper_luma(linear)-limit)/limit);
    }
    // Compress overbright reflections with a continuous shoulder. Scaling
    // all channels together keeps cheek and lip colors in direct noon sun.
    let peak=max(linear.r,max(linear.g,linear.b));
    if peak>.64 {
        linear*=(1.-.36/(1.+(peak-.64)/.36))/peak;
    }
    let base=srgb_output(max(linear,vec3(0.)));
    let pigment=u.custom[6];
    var color=base;
    if pigment.w==4. {
        // Luminous piping on the lift weave.
        color+=vec3(.05,.62,.77)*smoothstep(.29,.53,base.b);
    }
    let immersed=mix(color,vec3(.11,.45,.45),.21*wet);
    let hit=mix(immersed,vec3(.99,.82,.57),.75*u.custom[3].x);
    var coverage=value.a;
    if kind==5. {coverage=smoothstep(.07,.81,vesper_coverage);}
    if kind==6. && u.custom[8].w==1. {coverage=1.-.48*u.custom[7].y;}
    if kind==7. {coverage=.62;}
    return vec4(mix(hit,u.fog_color.rgb,haze),coverage);
}

// The pit's unorm canvas takes display RGB. glTF PBR yields linear light, and
// the renderer may have mixed its fog into that. Here it is taken out, and mixed in
// again as display RGB.
fn transform_output(value:vec4<f32>)->vec4<f32>{
    let p=fragment_surface.view_position;
    let fog=select(0.,smoothstep(u.fog_params.y,u.fog_params.z,-p.z),u.fog_params.x==1.);
    if vanished(fragment_surface.position) {discard;}
    if fog>=.99999 {return vec4(u.fog_color.rgb,value.a);}
    var linear=(value.rgb-u.fog_color.rgb*fog)/(1.-fog);
    // Positive cutaway distances belong to the local pilot.
    if u.custom[3].w>0. {
        let material=u.custom[7].x;
        if material<3. || material==10. || material==14. || (material>=4. && material<=7.) || length(p)<u.custom[3].w {discard;}
    }
    // A peer crossing the camera must not block the controlled player.
    if u.custom[3].w<0. {
        // Ground portraits fade the owner from -2 (out) to -1. Peers
        // keep the ordinary cutaway at -1. The falconer uses -0.5 so
        // the face beside a perched bird stays solid at portrait zoom.
        let d=length(p);
        let coverage=select((2.+u.custom[3].w)*smoothstep(.19,.68,d),
                            smoothstep(.13,.31,d),u.custom[3].w>-.75);
        let pattern=fract(52.9829189*fract(dot(floor(fragment_surface.clip.xy),vec2(.06711056,.00583715))));
        if coverage<=pattern {discard;}
    }
    let depth=u.custom[3].z-fragment_surface.position.y;
    let wet=smoothstep(-.05,.05,depth)*step(.002,u.custom[2].w);
    let kind=u.custom[7].x;
    if kind>=4. && kind<=6. {
        // Compress the grazing lobe before a narrow fiber becomes a
        // flashing white pixel against a much darker background.
        let limit=.15+vesper_luma(fragment_diffuse.rgb)*1.9;
        linear=linear/(1.+max(0.,vesper_luma(linear)-limit)/limit);
    }
    // Under the hair of a portrait it is dark. Any darker flickers in the gaps.
    let cut=u.custom[8].w;
    if kind==4. && u.custom[7].y==2. && cut!=12. {linear*=.6;}
    // Compress overbright reflections with a continuous shoulder. Scaling
    // all channels together keeps cheek and lip colors in direct noon sun.
    // The fitting room adds up light instead, and develops the picture as a
    // whole (develop.wgsl). But for the eyes: their highlights are larger than
    // the lamp they mirror, and as light of a lamp they would glow.
    let peak=max(linear.r,max(linear.g,linear.b));
    if (!STAGE || kind==2.) && peak>.64 {
        linear*=(1.-.36/(1.+(peak-.64)/.36))/peak;
    }
    let base=srgb_output(max(linear,vec3(0.)));
    let pigment=u.custom[6];
    var color=select(base,max(linear,vec3(0.)),STAGE);
    if pigment.w==4. {
        // Luminous piping on the lift weave.
        let glow=vec3(.05,.62,.77)*smoothstep(.29,.53,base.b);
        color+=select(glow,glow*glow,STAGE);
    }
    let immersed=mix(color,vec3(.11,.45,.45),.21*wet);
    let hit=mix(immersed,vec3(.99,.82,.57),.75*u.custom[3].x);
    var coverage=value.a;
    if kind==5. || kind==6. {
        // Four samples know only quarters. Spread some of what is between them.
        let grain=fract(52.9829189*fract(dot(floor(fragment_surface.clip.xy),vec2(.06711056,.00583715))));
        coverage=floor(vesper_coverage*4.+.2+.6*grain)*.25;
    }
    if kind==4. {coverage=vesper_coverage;}
    if kind==7. {coverage=.62;}
    return of_room(vec4(mix(hit,u.fog_color.rgb,fog),coverage));
}

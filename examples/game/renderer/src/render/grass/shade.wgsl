fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let t = s.uv.y;
    let side = abs(s.uv.x);
    let leaf_style = cinematic() && s.color.a>=0.;
    let V = normalize(u.camera.xyz-s.position);
    // The moon takes over from the sun, as in atmosphere.rs.
    let L = select(climate.sun.xyz,climate.moon.xyz,climate.moon.w>.55);
    var N = normalize(s.local_normal);
    if dot(N,V)<0. {N = -N;}
    // Sky light, self-occlusion and a thin translucent margin. Preserve
    // the soil's directional shadows from architecture, rocks and actors.
    // At the crown, several overlapping leaves shade each other. The tip
    // still receives light, including the fine forward-scattered margin.
    let occlusion = select(.20+.80*smoothstep(.0,.75,t),.11+.89*smoothstep(.05,.88,t),leaf_style);
    let diffuse = .27+.73*max(0.,dot(N,L));
    let through = max(0.,dot(-N,L));
    let rim = pow(max(0.,dot(-V,L)),5.);
    let gleam = pow(max(0.,dot(N,normalize(V+L+vec3(.00001)))),19.);
    let sky = mix(vec3(.022,.048,.094),vec3(.26,.365,.45),skylight());
    let evening = 1.-climate.sun.w;
    let day = climate.solar.w*below_clouds(s.position);
    var shadow = 1.;
    if RECEIVE_SHADOW {
        for(var i=0u;i<light_count();i++){
            if u.shadow_params[i].x>0. {
                shadow *= shadow_visibility(i,s.position,vec3(0.,1.,0.));
            }
        }
    }
    // Weak enough that a meadow at night is as dark as the stones around it.
    let beam = (day*climate.solar.rgb + evening*climate.optics.w*vec3(.10,.11,.16))*shadow;
    let scatter = vec3(1.18,1.,.50)*through*(.54+rim*.68);
    let spine = 1.-smoothstep(.005,.15,side);
    let edge = smoothstep(.76,.99,side);
    let detail = max(s.color.a,0.)*(.20*edge+.16*spine-.09*side);
    let body_tint = mix(vec3(.49,.62,.52),vec3(1.15,1.08,.87),t);
    let stem_tint = select(mix(vec3(.61,.68,.60),vec3(1.24,1.14,.84),t),body_tint,leaf_style);
    let tip = select(stem_tint,vec3(1.),s.color.a<0.);
    let body = s.color.rgb * tip * (1.+detail);
    let indirect = sky*(.87+.25*max(N.y,0.)) + climate.optics.x*.6;
    // Blades throw the light on to one another, so the shaded side is not dark.
    var fires = vec3(0.);
    for(var i=0u;i<light_count();i++){
        if light_type(i)!=1. || all(u.light_color[i].rgb<=vec3(0.)) {continue;}
        let way = u.light_position[i].xyz-s.position;
        let far = length(way);
        let fades = saturate(1.-pow(far/u.light_params[i].x,4.));
        fires += u.light_color[i].rgb*(over_rim(i,s.position)*fades*fades/max(far*far,.01)*(.3+.7*abs(dot(N,way/max(far,.01)))));
    }
    var light = .31830989*fires + 1.35*indirect + beam * (1.25*diffuse + 1.5*scatter + vec3(.40,.36,.22));
    var wax = (gleam*(.031+.057*climate.haze.w)+.036*rim*edge) * beam;
    if leaf_style {
        // Restrained transmission is strongest in the thin upper blade
        // and at the silhouette of its rolled margin. Shaded leaf masses
        // stay green while a few sunward tips pick up warm flecks.
        let transmitted = vec3(.92,1.05,.46)*through*(.29+.42*rim)*smoothstep(.21,.90,t);
        let diffuse_lobe = .94*diffuse + vec3(.10,.13,.075);
        light = .31830989*fires + 1.12*indirect + beam*(diffuse_lobe+transmitted);
        wax = (gleam*(.021+.042*climate.haze.w)+.028*rim*edge)*beam*smoothstep(.28,.92,t);
    }
    // The game targets an unorm canvas. The developed world keeps this
    // light in its scene radiance, while the legacy finish encodes here.
    let color = max((body*light + wax)*occlusion*paw_shade(s.position), vec3(0.));
    if cinematic() {return aired_linear(vec4(color,1.),s);}
    return aired(vec4(select(12.92*color,1.055*pow(color,vec3(1./2.4))-.055,color>vec3(.0031308)),1.),s);
}

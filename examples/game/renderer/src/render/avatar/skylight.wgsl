// A patch of sunlit street throws a warm fill back up. Look around the feet,
// outside the figure's own contact shadow. The wide cascade and a common
// origin for all the skinned pieces keep the fill steady as limbs move.
fn vesper_bounce()->f32 {
    let m=u.shadow_matrices[0];
    if !RECEIVE_SHADOW {return 1.;}
    if m[3].w==0. {return 1.;}
    let foot=u.model[3].xyz+vec3(0.,.18,0.);
    let center=m*vec4(foot,1.);
    var exposure=0.;
    let places=array<vec2<f32>,4>(vec2(.85,.23),vec2(-.23,.85),vec2(-.85,-.23),vec2(.23,-.85));
    for(var i=0u;i<4u;i++) {
        let q=center+m[0]*places[i].x+m[2]*places[i].y;
        let occlusion=textureSampleCompareLevel(shadow_atlas,shadow_sampler,q.xy*vec2(.5,-.5)+.5,0,q.z);
        exposure+=select(occlusion,1.,any(abs(q.xy)>vec2(1.)));
    }
    return .25*exposure*below_clouds(foot);
}

// The world hemisphere also lights scenery painted in display colours.
// Vesper's linear materials need a softer, cooler sky over a much dimmer
// ground. Replace just the indirect diffuse term, before the BRDF and AO.
fn vesper_air(s:VertexOut,m:LitSurface)->LitSurface {
    var change=vec3(0.);
    if cinematic() {
        let n=(vec4(m.normal,0.)*u.view).xyz;
        let up=clamp(.5+.5*n.y,0.,1.);
        let sun=climate.sun.xyz;
        let day=climate.sun.w;
        let clear=climate.solar.w;
        var sky=mix(vec3(.53,.63,.78),vec3(.42,.48,.56),day)
            -vec3(.12,.13,.14)*clear;
        let soil=mix(vec3(.32,.30,.28),vec3(.15,.14,.12),day);
        var ground=mix(soil,sky,.72*climate.ground.x);
        if clear>.001 {
            ground+=vec3(.27,.235,.20)*climate.solar.rgb*clear*vesper_bounce();
        }
        // Soft secondary light scattered through neighbouring locks. The
        // directional strand highlights already account for the key light.
        let kind=u.custom[7].x;
        if kind==4. || kind==5. {
            let ray=reflect(normalize(s.position-u.camera.xyz),n);
            let crown=smoothstep(-.38,.63,ray.y);
            sky+=vec3(.12+.55*crown);
        }
        // The quadrant towards the sun is brighter even on a backlit face.
        let bright=dot(n,sun);
        let scattered=climate.solar.rgb*clear*(.08+.16*bright);
        change=-u.ambient.xyz*(1.-mix(ground,sky,up));
        for(var i=0u;i<light_count();i++) {
            if light_type(i)==3. {
                change-=mix(u.light_params[i].xyz*(1.-ground),u.light_color[i].xyz*(1.-sky-scattered),up);
            }
        }
    }
    return receive_sky(s,m,.48,select(0.,.22,translucent),change);
}

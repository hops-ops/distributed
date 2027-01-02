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

// How much light from all around comes to a place on a face, of what an open one gets. Chest and
// shoulders hide the ground from it, and brow and cheeks most of the sky from an eye: the red of a
// face is how open it is (vesper/eyes.mjs). Without this the sky fills what the sun has modelled,
// and a face in the pit is flat. In the creator black lamps find out the same (stage.wgsl). Above 1
// is what the sunlit walls and the grass throw back, or a face with the sun behind it is black.
fn vesper_open(s:VertexOut,n:vec3<f32>)->f32 {
    let kind=u.custom[7].x;
    if !cinematic() || kind>3. {return 1.;}
    let around=mix(1.2,1.75,clamp(.5+.5*(vec4(n,0.)*u.view).y,0.,1.));
    return around*select(1.,mix(.28,1.,smoothstep(.1,.75,s.color.r)),kind==1.);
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
        // Locks have no gaps, where the hair of a portrait is in its own shade. With as much
        // of the sky as skin gets they are paler than that, and change as they come closer.
        let kind=u.custom[7].x;
        if !PORTRAIT && (kind==4. || kind==5.) {sky*=.6;}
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
    // Skin that scatters (scattered.wgsl) has only a part of its colour here, for the light of
    // the sun and the fires. Nobody scatters what comes from everywhere, nor the lamps of a
    // street: of that it gives back all.
    let own=select(vec3(1.),vesper_own,PORTRAIT);
    let part=fragment_diffuse;
    fragment_diffuse=vec4(part.rgb/own,part.a);
    let open=vesper_open(s,m.normal);
    var lit=receive_sky(s,m,.48,select(0.,.22,translucent),change,open);
    fragment_diffuse=part;
    // The renderer adds the same to `light_map`.
    var fill=u.ambient.rgb;
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {
            let way=(u.view*vec4(u.light_position[i].xyz,0.)).xyz;
            fill+=mix(u.light_params[i].xyz,u.light_color[i].rgb,.5*dot(m.normal,way)+.5);
        }
    }
    lit.light_map=(lit.light_map+fill)*open/own-fill;
    // That was all of the sky and of what the ground throws back. The film would add both once
    // more, and a grey to what is black: a twentieth of the light comes off anything there.
    // Skin was pale with it, and dark hair grey. Clothes are seen as the walls are.
    let kind=u.custom[7].x;
    material_light_owned=cinematic() && (kind<8. || kind==16.);
    return lit;
}

// Gather sunlight reflected off the floor, including portions outside the
// picture. The live atlas sees shutters, door leaves and damage. Sample a
// wider footprint toward the ceiling, clipped to this storey on every side.
fn floor_bounce(world:vec3<f32>,normal:vec3<f32>)->vec3<f32> {
    let floor=params[0].z;
    let ceiling=params[0].w;
    let albedo=vec3(params[2].w,params[5].w,params[6].w);
    if floor>=ceiling || params[8].w<.5 || all(albedo==vec3(0.)) {return vec3(0.);}
    let bounds=params[10];
    let h=world.y-floor;
    if h<=.05 || world.y>ceiling+.08 || normal.y>.85 ||
        any(world.xz<bounds.xy-.08) || any(world.xz>bounds.zw+.08) {return vec3(0.);}
    let projection=mat4x4<f32>(params[12],params[13],params[14],params[15]);
    let mid=world.xz+normal.xz*(.17+.50*h);
    let scale=.17+.38*h;
    let turn=mat2x2<f32>(-.73736888,.67549029,-.67549029,-.73736888);
    var direction=vec2(1.,0.);
    var lit=0.;
    for(var i=0;i<8;i++) {
        let xz=mid+direction*scale*sqrt((f32(i)+.5)/8.);
        direction=turn*direction;
        if all(xz>bounds.xy) && all(xz<bounds.zw) {
            let hit=vec4(xz.x,floor+.075,xz.y,1.);
            lit+=sunlight(projection*hit,.00009);
        }
    }
    let view=(1.-smoothstep(.30,3.5,h))*(.5-.5*normal.y);
    return albedo*view*(lit/8.);
}

// A short cosine-weighted screen-space gather. The radiance comes from
// the unmodified scene. Never feed the previous composite back into it.
fn effect(uv:vec2<f32>)->vec4<f32> {
    let at=pixel(uv);
    let s=textureLoad(history_texture,at,0);
    let fade=visible_depth(s.w);
    if fade<=0. || dot(s.xyz,s.xyz)<.5 {return vec4(0.);}
    let q=eye_ray(center_of(at))*s.w;
    let n=s.xyz;
    let world_n=world_vector(n);
    let world=params[2].xyz+world_vector(q);
    let probes=irradiance(world+world_n*.45);
    // Diffuse irradiance integrates the upper hemisphere. Light reflected
    // from sunlit ground also reaches vertical walls and shadowed slopes.
    // Both off-screen terms lose strength under overhead geometry.
    let hemisphere=.5+.5*world_n.y;
    let sky=mix(params[11].rgb,params[6].rgb,.52)*(.28*hemisphere*probes.w);
    let solar=params[8].rgb*max(0.,params[7].w)*max(0.,params[7].y);
    let ground_bounce=solar*mix(.38,.14,hemisphere)*probes.w;
    let distant=sky+ground_bounce+solar*floor_bounce(world,world_n)+min(probes.rgb,vec3(2.4))*.20;
    if i32(params[4].w)==6 {return vec4(distant,1.);}
    let reach=min(1.95,s.w*.55);
    let radius=min(110.,reach*params[1].y/(2.*s.w*params[0].y));
    let count=i32(select(6.,select(10.,16.,params[3].w>=3.),params[3].w>=2.));
    var energy=vec3(0.);
    // A fixed low-discrepancy pattern avoids shimmer with no history.
    var direction=vec2(1.,0.);
    // Rotate by the fixed golden angle (2.39996323 radians) at each step.
    let rotation=mat2x2<f32>(-.73736888,.67549029,-.67549029,-.73736888);
    for(var i=0;i<count;i++){
        let t=(f32(i)+.5)/f32(count);
        let there=at+vec2<i32>(round(radius*t*direction));
        direction=rotation*direction;
        if any(there<vec2(0)) || any(there>=vec2<i32>(params[1].xy)){continue;}
        let surface=textureLoad(history_texture,there,0);
        let v=eye_ray(center_of(there))*surface.w-q;
        let r2=dot(v,v);
        if r2>.0004 && r2<reach*reach {
            let dir=v*inverseSqrt(r2);
            let receive=max(0.,dot(n,dir)-.04);
            let emit=max(0.,dot(surface.xyz,-dir));
            if receive>0. && emit>0. {
                let fall=1.-r2/(reach*reach);
                let incoming=clamp(textureLoad(input_texture,there,0).rgb,vec3(0.),vec3(3.));
                energy+=incoming*(receive*emit*fall*fall);
            }
        }
    }
    return vec4(min(distant+energy*(3.2/f32(count)),vec3(1.8)),fade);
}

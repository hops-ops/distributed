@group(1) @binding(2) var tiles:texture_2d<f32>;
@group(1) @binding(4) var spans:texture_2d<f32>;
@group(1) @binding(6) var filtered_rays:texture_2d<f32>;
@group(1) @binding(8) var raw_rays:texture_2d<f32>;
@group(1) @binding(10) var ray_surfaces:texture_2d<f32>;

// Perspective-correct depth interval while traversing a tile in pixel space.
fn z_at(s:f32,inverse:vec2<f32>)->f32 {
    return 1./max(.00001,inverse.x+inverse.y*s);
}
fn leave_tile(p:vec2<f32>,reciprocal:vec2<f32>,moving:vec2<bool>,forward:vec2<f32>,width:f32)->f32 {
    let next=(floor(p/width)+forward)*width;
    let dt=select(vec2(1.e4),(next-p)*reciprocal,moving);
    return max(.05,min(dt.x,dt.y)+.05);
}
fn overlaps(ray:vec2<f32>,bin:vec2<f32>,thickness:f32)->bool {
    return max(ray.x,ray.y)>=bin.x && min(ray.x,ray.y)<=bin.y+thickness;
}
fn trace(start:vec3<f32>,r:vec3<f32>,roughness:f32)->vec4<f32> {
    let near=params[0].z;
    var reach=select(18.,30.,params[3].w>=3.);
    if r.z<0. {reach=min(reach,(near*1.5-start.z)/r.z);}
    if reach<.2 {return vec4(0.);}
    let last=start+reach*r;
    let a=eye_uv(start)*params[1].xy;
    let delta=eye_uv(last)*params[1].xy-a;
    let extent=length(delta);
    if extent<2. {return vec4(0.);}
    let direction=delta/extent;
    // Every hierarchy level traverses the same screen-space ray.
    let moving=abs(direction)>=vec2(.00001);
    let reciprocal=1./select(vec2(1.),direction,moving);
    let forward=select(vec2(0.),vec2(1.),direction>vec2(0.));
    let inverse=vec2(1./start.z,(1./last.z-1./start.z)/extent);
    var s=1.5;
    let limit=i32(select(24.,44.,params[3].w>=3.));
    for (var i=0;i<limit;i++) {
        let at=a+s*direction;
        if s>extent || any(at<vec2(0.)) || any(at>=params[1].xy){break;}
        let z=z_at(s,inverse);
        let thickness=min(.48,.055+z*.018);
        let p=vec2<i32>(at);
        let wide=min(extent-s+.05,leave_tile(at,reciprocal,moving,forward,16.));
        let chunk=textureLoad(spans,p/16,0).xy;
        if !overlaps(vec2(z,z_at(s+wide,inverse)),chunk,thickness) {
            s+=wide; continue;
        }
        let narrow=min(extent-s+.05,leave_tile(at,reciprocal,moving,forward,4.));
        let cell=textureLoad(tiles,p/4,0).xy;
        if !overlaps(vec2(z,z_at(s+narrow,inverse)),cell,thickness) {
            s+=narrow; continue;
        }
        let surface=textureLoad(history_texture,p,0);
        let step=leave_tile(at,reciprocal,moving,forward,1.);
        let next=z_at(s+step,inverse);
        let side=dot(surface.xyz,-r);
        if overlaps(vec2(z,next),surface.ww,thickness) && side>.04 {
            let h=center_of(p);
            let confidence=edge_weight(h)*smoothstep(1.,7.,s)*
                (1.-smoothstep(.7,1.,s/extent))*smoothstep(.04,.38,side);
            // Subpixel roughness at a hit. Confine the footprint to the
            // reflector's neighbourhood rather than smearing the whole image.
            let c=textureSampleLevel(input_texture,input_sampler,h,0.).rgb;
            let footprint=.5+min(8.,roughness*roughness*(2.+.10*s));
            let spread=vec2(footprint)/params[1].xy;
            let nearby=textureSampleLevel(input_texture,input_sampler,h+spread,0.).rgb
                +textureSampleLevel(input_texture,input_sampler,h-spread,0.).rgb;
            return vec4(min(c*.5+nearby*.25,vec3(4.)),confidence);
        }
        s+=min(step,narrow);
    }
    return vec4(0.);
}
fn effect(uv:vec2<f32>)->vec4<f32> {
    let p=pixel(uv);
    let sample=textureLoad(history_texture,p,0);
    let n=sample.xyz;
    let q=eye_ray(center_of(p))*sample.w;
    let fade=visible_depth(q.z);
    if fade<=0. || dot(n,n)<.5 {return vec4(0.);}
    let source=textureLoad(input_texture,p,0);
    let world_n=world_vector(n);
    var material=dg_material(source.a);
    var gloss=dg_gloss(material)*dg_transport_weight(source.a)*(1.-dg_scatter(source.a));
    // Tagged shaders already supply their wet or dry surface response.
    // Ordinary opaque materials keep the SDK's rain film on exposed ground.
    if source.a==1. && params[2].w>0. && world_n.y>.7 {
        let point=params[2].xyz+world_vector(q)+world_n*.65;
        gloss=params[2].w*rain_exposure(point)*smoothstep(.7,.94,world_n.y);
        material=vec2(.12,0.);
    }
    if gloss<=.002 {return vec4(0.);}
    let v=unit(q);
    let cosine=clamp(dot(-v,n),0.,1.);
    let r=reflect(v,n);
    let reflected=world_vector(r);
    let world=params[2].xyz+world_vector(q)+world_n*.25;
    // Rough lobes receive a wider section of the environment. The local
    // probe contributes reflected light even when a ray leaves the screen.
    let broad=unit(mix(reflected,world_n,material.x*material.x*.8));
    let probe=irradiance(world+reflected*2.);
    let fallback=environment(broad)*probe.w+min(probe.rgb*.13,vec3(.7));
    let definition=dg_trace_definition(material.x);
    var hit=vec4<f32>(0.);
    if params[10].y>1.5 && definition>.002 {
        // The denoiser already traced and filtered the same material's lobe.
        // Its half-resolution samples sit on even scene pixels; keep hits
        // only across continuous depth and normals when reconstructing them.
        let ray=p/2;
        let guide=textureLoad(ray_surfaces,ray,0);
        let delta=abs(guide.w-q.z)/max(q.z,.1);
        let matching=smoothstep(.65,.94,dot(guide.xyz,world_n))*(1.-smoothstep(.012,.045,delta));
        let confidence=textureLoad(raw_rays,ray,0).a*matching;
        hit=vec4(textureLoad(filtered_rays,ray,0).rgb,confidence);
    } else if definition>.002 {
        hit=trace(q+n*(.018+.002*q.z),r,material.x);
    }
    // Metals carry the surface's chroma into reflected light. Recover a
    // bounded hue from the forward material when its albedo is unavailable.
    let pigment=clamp(source.rgb/max(.03,max(source.r,max(source.g,source.b))),vec3(.16),vec3(1.));
    let tint=mix(vec3(1.),pigment,smoothstep(.08,.58,material.y));
    let radiance=mix(fallback,hit.rgb,hit.w*definition)*tint;
    let f0=mix(.04,.72,material.y);
    let fresnel=f0+(1.-f0)*pow(1.-cosine,5.);
    return vec4(radiance,fade*gloss*min(.66,.025+fresnel*.84));
}

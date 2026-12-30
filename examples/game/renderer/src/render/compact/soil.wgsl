// Retain the gameplay fields on a CPU rasterizer. Two filtered samples
// of the existing soil texture replace the per-pixel rock and turf scans.
@group(1) @binding(4) var s6k_atlas:texture_2d_array<f32>;
@group(1) @binding(5) var s6k_atlas_smp:sampler;

fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f {
    let holds=smoothstep(.55,.85,n.y)*smoothstep(.05,.30,p.y-climate.ground.w);
    return p+vec3f(0.,.064*holds*smoothstep(.1,.8,climate.ground.x),0.);
}

fn shade(s:VertexOut,base:vec4f)->vec4f {
    let p=s.uv1*40.;
    let cut=max(0.,-s.uv2.x);
    let up=s.local_normal.y;
    // Project across the bank on steep slopes, keeping the same phase
    // on opposite sides of the room boundary.
    let normal=abs(cross(dpdx(s.position),dpdy(s.position)));
    let along=select(p.x,p.y,normal.x>normal.z);
    let uv=select(p,vec2f(along,s.position.y),normal.y<max(normal.x,normal.z));
    let detail=textureSample(color_map,color_sampler,uv*.70).r;
    let broad=textureSample(color_map,color_sampler,uv.yx*.15).r;
    let grain=clamp((detail-.83)*2.5,-.45,.42);
    let cloud=clamp((broad-.83)*3.,-.62,.62);
    let height=s.position.y-climate.ground.w-water_stage(s.uv1).x;
    let damp=select(max(1.-smoothstep(.0,.25,height),climate.haze.w),climate.haze.w,s.uv2.y < -.5);
    let across=dpdx(p); let down=dpdy(p);
    let footprint=max(length(dpdx(s.position.xz)),length(dpdy(s.position.xz)));
    var color=s.color.rgb;
    if cut<.10 {
        let grass=smoothstep(.012,.114,color.g-.81*color.r)*smoothstep(.08,.36,height);
        let dry=clamp(climate.grass.x*.6+climate.grass.y*.56+climate.grass.z*.72+s.uv2.x*.6,0.,1.);
        let straw=dot(color,vec3f(.25,.66,.09))*vec3f(1.6,1.08,.42);
        let pasture=mix(color*vec3f(.71,.72,.64),straw,dry);
        color=mix(color,pasture,grass);
        // Preserve the optional ground bake. Sample only the albedo from
        // the same atlas and UVs. The software pass uses mesh normals.
        if u.custom[0].x!=0. {
            let layer=select(select(2,3,moss_hint(s,cloud)),1,s.color.a<.65);
            let albedo=textureSampleGrad(s6k_atlas,s6k_atlas_smp,p*.18,layer,across*.18,down*.18);
            color=mix(color,s6k_srgb(albedo.rgb),.72);
        }
        let canopy=smoothstep(.07,.76,s.uv2.y);
        color*=.85-.29*canopy;
        let point=verge_point(s.position.xz*vec2f(1.,-1.));
        let page=verge_page(point.room);
        let verge=verge_profile(point,page,verge_side(point.local));
        color=mix(color,vec3f(.163,.117,.069),.87*verge*smoothstep(.05,.22,height));
        if burn_data[0]!=0u && height>0. && verge_core(page,point.local)!=255u {
            let mark=fire_ground(p,grain,cloud);
            color=mix(color,vec3f(.03,.021,.017),smoothstep(.05,.8,mark.x));
            color+=vec3f(.82,.071,.007)*mark.y;
        }
        let frost=smoothstep(.01,.84,climate.ground.x+.12*cloud)*smoothstep(.27,.84,up);
        color=mix(color,vec3f(.82,.87,.91),frost*smoothstep(.01,.23,height));
    }
    if cut>0. {
        let band=cut+.047*sin(dot(p,vec2f(.8,1.34)))+.09*cloud+.035*grain;
        let seam=smoothstep(.83,.98,sin(24.*band+cloud));
        let clay=mix(vec3f(.09,.043,.018),vec3f(.222,.121,.067),smoothstep(.12,.25,band));
        let rock=mix(vec3f(.123,.101,.079),vec3f(.251,.217,.173),.5+cloud*.67);
        let shelter=max(smoothstep(.22,.86,-up),clamp(-s.uv2.y-1.,0.,1.));
        let stone=mix(clay,rock,max(shelter,smoothstep(.58,1.19,band)));
        color=mix(color,stone*(1.-.19*seam)*(1.-.47*shelter),smoothstep(0.,.10,cut));
    }
    if climate.contacts[0].w>0. && footprint<.22 && length(s.view_position)<42. && up>.25 {
        let ruts=ground_ruts(s.position.xz,footprint);
        color=color*(1.-.48*ruts.z)+vec3f(.05,.035,.022)*ruts.w;
    }
    color*=1.-foot_contact(s.position)*smoothstep(.26,.76,up);
    return vec4f(color*(1.+.50*grain+.25*cloud)*(1.-.31*damp),1.);
}

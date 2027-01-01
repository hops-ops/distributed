// The packed material codes, pavement footprints, traffic and cutaways
// are identical to the full pass. Use one filtered pigment per fragment.
fn shade(vertex:VertexOut,unpainted:vec4f)->vec4f {
    let s=stone_surface(vertex);
    let id=craft(s);
    let code=finish_code(s);
    let city=(code&CITY)!=0;
    let paved=pavement(s);
    let fresh=fresh_rock(s,id,paved);
    let p=s.local_position;
    let path=vec2f(.13,-.29)*p.y+p.xz;
    let salt=floor(s.uv2.y)/64.;
    let uv=select(s.uv,path*.48+vec2f(salt,-salt*.7),paved || id==4);
    let pixel=fwidth(p.xz);
    let weave_pixel=clamp(max(length(dpdx(s.uv)),length(dpdy(s.uv))),.004,.10);
    let layer=select(id,4,id>=11 || (paved && id!=6));
    let layer_base=select(0,11,climate.region_stone.w>.5 && id<11);
    let surface=textureSample(pigment_layers,pigment_sampler,uv,layer+layer_base);
    let grain=textureSample(mineral_face,mineral_sampler,path*1.31+salt).zw;
    if masonry_hidden(s,paved) {discard;}
    let deposits=masonry_deposition(s);
    var color=s.color.rgb*(.78+.60*surface.rgb);
    if use_finish(s,id) {color=unpainted.rgb*(.79+.45*s.color.rgb);}
    if fresh {color=s.color.rgb*(.76+.35*surface.r);}
    if city && !paved && (code&31)>=24 {
        color=city_weave(s.uv,code&31,color,weave_pixel);
    }
    if paved {
        if city {
            let look=s.position-u.camera.xyz;
            let slant=look.xz*vec2f(1.,sign(u.model[2].z))/max(-look.y,.05*length(look.xz)+.01);
            street_finish=street(p.xz,pixel,color,slant,s.color.rgb,deposits.y);
            color=street_finish.color;
            road_light=street_contacts(s.position);
            if abs(s.position.y)<.18 {
                if climate.contacts[0].z>.5 {
                    color*=1.-.63*street_rubber(s.position.xz,pixel);
                }
            }
        } else {
            // Paving has a radial chart. The wear on a lip runs
            // into its joint and stays on the stone as the bed falls.
            let lip=smoothstep(.31,.98,s.uv2.x);
            let low=clamp(.52+1.45*(grain.x-.5)-.32*grain.y,.15,.77);
            let moss=smoothstep(.54,1.06,lip*.66+.65*grain.y+(.50-grain.x)*1.7);
            let plant=mix(vec3f(.025,.042,.014),vec3f(.12,.14,.058),low);
            let face=s.color.rgb*low*(.62+.30*surface.r)*(1.-.44*lip);
            color=mix(face,plant,moss*select(.2,.82,id==2 || id==3));
        }
    }
    let up=smoothstep(.2,.92,s.local_normal.y);
    if up>.35 && length(s.view_position)<34. {
        var shadow=foot_contact(s.position);
        if !city || !paved {shadow=max(shadow,vehicle_shadow(s.position));}
        road_light.w=max(road_light.w,shadow*up);
    }
    film.x=deposits.y;
    var rain=film.x*(.08+.18*up);
    if city && paved {
        film=street_finish.film*up*(1.-deposits.x);
        rain=.32*film.x+.25*film.y;
    }
    if paved && !city && climate.contacts[0].z>.5 && up>.35 && length(s.view_position)<40. {
        color*=1.-.63*street_rubber(s.position.xz,pixel)*up;
    }
    if paved && up>.35 && length(s.view_position)<24. {
        let sole=tread_mask(s.position,max(pixel.x,pixel.y),true)*up*(1.-film.y);
        color*=1.-.45*sole;
        film.x=max(film.x,.92*sole);
    }
    color=mix(color*(1.-rain),vec3f(.84,.89,.93),up*deposits.x);
    return vec4f(color*(1.-road_light.w),1.);
}

fn transform_surface(vertex:VertexOut,input:LitSurface)->LitSurface {
    let s=stone_surface(vertex);
    let id=craft(s);
    var lit=input;
    lit.normal=normalize(s.normal);
    lit.metalness=select(.02,.71,id==7 || id==10);
    lit.roughness=.82-.42*lit.metalness-.21*film.x;
    if pavement(s) && (finish_code(s)&CITY)!=0 {
        // The inexpensive pass retains the same dampness and roughness
        // guides without the full material's analytic reflection model.
        lit.roughness=mix(mix(street_finish.roughness,min(street_finish.roughness,.36),film.x),.07,film.y);
        lit.metalness=street_finish.metalness;
    }
    lit.emissive=road_light.rgb;
    if id==10 {lit.emissive+=s.color.rgb*(1.-climate.sun.w)*.63;}
    if id==12 {lit.emissive+=molten.hot.rgb*molten.hot.w;}
    if fresh_rock(s,id,pavement(s)) {return cut_light(s,lit,1.);}
    return lit;
}

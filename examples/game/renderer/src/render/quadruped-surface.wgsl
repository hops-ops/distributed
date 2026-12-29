fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    m.shadow_position=vec3(1.e6);
    let part=i32(round(s.uv.x));
    let info=u.custom[0];
    let color=pigment;
    let v=normalize(-s.view_position);
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let local=(u.view*vec4((u.normal*vec4(s.local_normal,0.)).xyz,0.)).xyz;
    if dot(local,local)>1.e-14 {
        let mapped=normalize(local);
        // Ribbons are two-sided but always lit from the skin outwards.
        m.normal=select(mapped,-mapped,dot(v,mapped)<0. && s.uv2.y<0.);
    }
    let a=cross(dy,m.normal);
    let b=cross(m.normal,dx);
    let area=dot(dx,a);
    let drift=dpdx(fibre_height)*a+dpdy(fibre_height)*b;
    let normal=m.normal;
    let bump=drift*sign(area)/max(1.e-11,abs(area));
    m.normal=normalize(normal-bump/max(1.,length(bump)*2.4));
    let edge=pow(1.-clamp(dot(normal,v),0.,1.),3.);
    let eye=part==4;
    let metal=part==9 || part==19 || part==24;
    let coat=has_coat(part,s.uv.y);
    let world=(transpose(u.view)*vec4(normal,0.)).xyz;
    receiver_normal=world;
    let sheen=select(select(.80,.49,part==18),.35,metal);
    let keratin=part>=10 && part<=17 && !coat;
    m.roughness=select(select(sheen,.46,keratin),nose_rough,part==5);
    if keratin && s.uv.y>=4. {m.roughness=.68;}
    if eye {m.roughness=mix(.73,.159,cornea);}
    if part==20 || part==23 || part==25 {m.roughness=select(.31,.25,part==20);}
    m.metalness=select(0.,.69,metal);
    if part==8 {m.roughness=.54;}
    if part==19 {
        m.metalness=inlay*.63;
        m.roughness=.211+inlay*.107;
    }
    m.emissive=color*(.017+.19*cornea)+vec3(.99,1.,1.12)*catchlight;
    if coat {
        // Where sunlight skims the coat, adjacent hairs share most of
        // the same light. Ease into shadow over the smooth skin and
        // keep a short lock from pointing back across the horizon.
        for(var i=0u;i<light_count();i++) {
            if light_type(i)==0. && u.shadow_params[i].x!=0. && any(u.light_color[i].rgb>vec3(0.)) {
                let facing=dot(world,u.light_position[i].xyz);
                dazzle*=smoothstep(0.,.23,facing);
                let relief=.14+.86*smoothstep(0.,.542,facing);
                m.normal=normalize(mix(normal,m.normal,relief));
                break;
            }
        }
        m.roughness=clamp(.76-fur*.23-.431*damp,.312,.94);
        let lift=smoothstep(-.61,.74,world.y);
        m.emissive+=edge*(vec3(.018,.014,.009)+color*.18)*(.43+.57*lift)*(1.-.56*damp);
        m.thickness_color=vec3(.19,.102,.051)*sqrt(color);
        m.thickness=vec4(.27,.011,.64,3.2);
        m.thickness_scale=select(.72,2.,part==3)*(1.-.52*damp);
        if part==6 {
            m.roughness=mix(m.roughness,.365,lining);
        }
    }
    if part==4 || part==5 || part==20 || metal {
        let ray=(transpose(u.view)*vec4(reflect(-v,m.normal),0.)).xyz;
        // The upper lid occludes most of the sky, especially in a blink.
        let gloss=select(1.,nose_gloss,part==5);
        let reflectivity=select(select(gloss,.42,part==20),cornea*(.075+.142*lid_light),eye);
        let sky=smoothstep(.04,.64,ray.y)*(.027+edge*.085)*reflectivity*(1.-.71*evening());
        m.emissive+=vec3(.57,.76,1.)*sky*select(1.,.35,part==5);
        if metal {
            // The broad reflection of the sky and a thin line at the
            // horizon break over the rounded lip and buckle.
            let band=1.-smoothstep(.024,.20,abs(ray.y-.24));
            let wash=.116*smoothstep(-.21,.71,ray.y)+.32*band;
            let glint=wash*(1.-.76*evening())*select(1.,inlay,part==19);
            m.emissive+=glint*sqrt(color)*vec3(1.,.941,.79);
        }
        if eye {
            let horizon=smoothstep(.03,.17,ray.y)*(1.-smoothstep(.35,.94,ray.y));
            let clouds=(.016+.034*comb(ray.xz*vec2(19.,8.)))*(1.-.62*evening());
            m.emissive+=vec3(.62,.82,1.)*clouds*horizon*cornea*lid_light;
        }
        for(var i=0u;i<light_count();i++) {
            if light_type(i)==0. && any(u.light_color[i].rgb>vec3(0.)) {
                let d=max(0.,dot(ray,u.light_position[i].xyz));
                let sun=select(.3,.19,eye)*pow(d,select(87.,790.,eye))+
                        select(.035,.007,eye)*pow(d,select(14.,36.,eye));
                m.emissive+=reflectivity*u.light_color[i].rgb*sun;
            }
        }
    }
    let energy=select(select(vec3(.06,.54,1.),vec3(1.,.29,.032),info.x==4.),vec3(.82,.92,.17),info.x==5.);
    let guard=f32(u32(u.custom[3].w)&1u);
    let strength=max(info.w,guard*.66);
    if part>=26 {
        let facet=cross(dy,dx);
        if part==28 && dot(facet,facet)>1.e-19 {
            m.normal=normalize(select(-facet,facet,dot(v,facet)>0.));
        }
        m.metalness=charm_metal;
        m.roughness=.21+.12*charm_metal;
        m.emissive+=charm_light*(.82+.71*strength+.34*edge);
    }
    if part==19 {
        m.emissive+=inlay*(vec3(.335,.209,.081)+energy*(.23+1.27*strength));
    }
    if metal && info.y>=2. {
        let glint=select(.24+.76*edge,inlay,part==19);
        m.emissive+=glint*vec3(.62,.31,.072)*(.32+.021*min(floor(info.y),13.));
    }
    if part==8 {m.emissive+=energy*(.22+.31*edge)*strength;}
    if part==18 {
        // Travel along the raised ridges while charging,
        // leaving the grain of the horn visible during the charge.
        let line=fract(s.uv.y*8.-info.z*1.82);
        let sweep=smoothstep(.64,.97,line)*(1.-smoothstep(.96,1.,line));
        m.emissive+=energy*strength*(.083+.37*sweep+.23*edge);
    }
    // Keep the effect on the outline of the muzzle. The inside
    // of a bark should stay dark enough to see the tongue and teeth.
    let mouth=select(lining,1.,part==20 || part==23 || part==25);
    m.emissive+=energy*edge*strength*(.75-.68*mouth);
    return without_sky(s,m,.48);
}

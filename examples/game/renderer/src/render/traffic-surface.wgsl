fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    let finish=i32(round(s.uv.y));
    let view=normalize(-s.view_position);
    let glare=pow(1.-abs(clamp(dot(m.normal,view),-1.,1.)),3.);
    let ray=normalize((transpose(u.view)*vec4(reflect(-view,m.normal),0.)).xyz);
    let daylight=clamp(climate.sun.w,.0,1.);
    let air=mix(climate.haze.rgb,vec3(.48,.63,.82),.56);
    let wet=clamp(climate.haze.w,.0,1.);
    let bright=pow(clamp(dot(ray,climate.sun.xyz),.0,1.),63.);
    let horizon=smoothstep(-.13,.33,ray.y);
    // A broken line of eaves between the top of the shopfronts and sky.
    let azimuth=atan2(ray.z,ray.x);
    let facade=floor(azimuth*3.2);
    let cornice=.23+.355*fract(sin(facade*37.31)*568.213);
    let roof=smoothstep(cornice-.034,cornice+.026,ray.y);
    let glass=fract(vec2(18.*azimuth,ray.y*11.));
    let lights=step(.25,glass.x)*step(.3,glass.y)*step(.0,ray.y)*(1.-roof);
    let glow=mix(vec3(.25,.14,.076),vec3(.044,.068,.094),daylight)*lights;
    let wall=mix(vec3(.043,.046,.045),vec3(.155,.13,.109),horizon);
    let environment=mix(wall,air,roof)*(.19+.81*daylight)+glow;
    let sun=climate.solar.rgb*bright*daylight;
    m.roughness=.73-.16*wet;
    m.metalness=.04;
    m.emissive=.022*s.color.rgb;
    if finish==1 {
        m.roughness=.34-.09*wet;
        m.metalness=.27;
        m.emissive+=environment*(.082+.37*glare)+sun*.23+s.color.rgb*.044;
    } else if finish==2 {
        m.roughness=.265;
        m.metalness=.72;
        m.emissive+=environment*(.3+.26*glare)+sun*.43;
    } else if finish==3 {
        m.roughness=.146;
        m.metalness=.41;
        let h=select((s.local_position.y-.86)/.55,(s.local_position.y-1.3)/.77,u.custom[0].x>1.5);
        let transmission=1.-smoothstep(.82,1.,h);
        let sky_band=smoothstep(.1,1.3,h);
        let reflection=mix(environment,air*.71*daylight,.24*sky_band);
        m.emissive+=reflection*(.45+.39*glare)+sun*.63+vec3(.018,.028,.036)*transmission;
        m.emissive*=.65+.35*transmission;
    } else if finish==4 {
        m.roughness=.155;
        m.emissive+=s.color.rgb*mix(.021,.63+.95*(1.-daylight),u.custom[2].y);
    } else if finish==5 {
        m.roughness=.195;
        m.emissive+=vec3(1.,.023,.008)*(.052+.176*u.custom[2].y+.84*u.custom[1].w);
    } else if finish==6 {
        m.roughness=.23;
        let blink=step(.0,sin(climate.field.x*7.25))*step(.16,abs(u.custom[0].w));
        m.emissive+=s.color.rgb*(.039+blink*step(.0,-s.local_position.z*u.custom[0].w));
    }
    if finish==7 { m.emissive+=s.color.rgb*(.68-.22*daylight); }
    if finish==8 { m.emissive+=vec3(.93,.94,.99)*u.custom[2].w; }
    return without_sky(s,m,.48);
}

fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    m.shadow_position=vec3(1.e6);
    let part=i32(round(s.uv.x));
    let sheen=u.custom[2];
    let color=bird_ink;
    let v=normalize(-s.view_position);
    // The surface normal follows the bending primary, including its twist.
    let g=cross(dpdy(s.view_position),dpdx(s.view_position));
    let wing=part==1 || part==2 || (part>=14 && part<26);
    if wing && dot(g,g)>1.e-19 {
        m.normal=normalize(select(-g,g,dot(v,g)>0.));
        if part==1 || part>=16 {
            // Keep upturned barb edges on the lit side of the sheet.
            let axis=select(-flight_plane,flight_plane,dot(flight_plane,v)>0.);
            let vane=select(-m.normal,m.normal,dot(m.normal,axis)>0.);
            m.normal=normalize(vane+.6*axis);
        }
    }
    if !wing && part>=3 {
        let local=(u.view*vec4((u.normal*vec4(s.local_normal,0.)).xyz,0.)).xyz;
        if dot(local,local)>1.e-14 {
            m.normal=normalize(select(-local,local,dot(v,local)>0.));
        }
    }
    receiver_normal=(transpose(u.view)*vec4(m.normal,0.)).xyz;
    let edge=pow(1.-clamp(dot(m.normal,v),0.,1.),3.);
    m.roughness=.76;
    m.metalness=0.;
    m.emissive=color*(.038+edge*.105);
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let a=cross(dy,m.normal);
    let b=cross(m.normal,dx);
    let area=dot(dx,a);
    let shift=dpdx(down_relief)*a+dpdy(down_relief)*b;
    let bump=shift*sign(area)/max(1.e-11,abs(area));
    m.normal=normalize(m.normal-bump/max(1.,length(bump)*3.3));
    if part>=26 {
        if part==28 && dot(g,g)>1.e-19 {
            m.normal=normalize(select(-g,g,dot(v,g)>0.));
        }
        let ray=(transpose(u.view)*vec4(reflect(-v,m.normal),0.)).xyz;
        let line=1.-smoothstep(.026,.186,abs(ray.y-.27));
        let glow=.19*smoothstep(-.21,.71,ray.y)+.36*line;
        m.emissive+=glow*(1.-.76*evening())*sqrt(color)*charm_metal*vec3(1.,.94,.77);
        m.metalness=charm_metal;
        m.roughness=select(.21+.12*charm_metal,.53-.28*charm_metal,part==29);
        m.emissive+=charm_light*(.82+.71*length(sheen.rgb)+.34*edge);
    } else if part==4 {
        m.roughness=mix(.74,.14,eye_wet);
        let ray=(transpose(u.view)*vec4(reflect(-v,m.normal),0.)).xyz;
        let cloud=.029*smoothstep(-.04,.43,ray.y)+.022*comb(ray.xz*vec2(7.,4.));
        let sky=cloud*(1.-smoothstep(.49,.87,ray.y))*smoothstep(-.043,.32,ray.y);
        let sun=sky*eye_wet*(1.-.76*evening());
        m.emissive=color*(.04+.29*eye_wet)+glint*vec3(.96,1.,1.12)+sun*vec3(.68,.83,1.);
        m.emissive+=edge*(.13*color+vec3(.008,.005,.003))*(1.-eye_wet);
    } else if part==6 || part==11 {
        let ray=(transpose(u.view)*vec4(reflect(-v,m.normal),0.)).xyz;
        let dome=smoothstep(.071,.719,ray.y);
        let horizon=1.-smoothstep(.067,.359,abs(ray.y-.195));
        let gloss=(.022*dome+.039*horizon)*(.59+edge*.57)*(1.-.79*evening());
        m.emissive+=vec3(.72,.85,1.)*gloss;
        m.roughness=select(.33,.23,part==6 && s.uv.y>=4.);
    } else if part==13 {
        m.metalness=.81;
        m.roughness=.32;
    } else if part==12 || part==10 {
        m.metalness=.77*pad_metal;
        m.roughness=.57-.25*pad_metal;
    } else {
        m.thickness_color=vec3(.135,.083,.05)*sqrt(max(color,vec3(0.)));
        m.emissive+=edge*(color*.025+vec3(.008,.005,.003));
    }
    // The same charge travels along the vanes during the stoop and mend.
    if part==1 || part==2 || (part>=16 && part<26) {
        // A narrow gold or silver band grows in with the level-two trait.
        let t=s.uv.y-2.*feather_number(s.uv.y);
        let rank=floor(u.custom[3].w);
        if rank>=2. {
            let band=1.-smoothstep(.014,.039,abs(t-.86));
            let trim=mix(vec3(.66,.31,.053),vec3(.21,.69,.74),u.custom[3].y);
            m.emissive+=trim*band*(.17+min(rank,13.)*.013);
            m.roughness-=.35*band;
        }
        let line=1.-smoothstep(.02,.19,abs(t-sheen.w));
        m.emissive+=sheen.rgb*(line*.92+edge*.42+.08);
    }
    return without_sky(s,m,.48);
}

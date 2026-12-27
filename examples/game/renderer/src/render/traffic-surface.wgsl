fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    let reeds=(s.local_position.x+s.local_position.z)/.016;
    let near=1.-smoothstep(.25,.7,fwidth(reeds));
    if s.uv.x>=128. {
        let finish=u32(s.uv.y/64.);
        if finish==11u {
            m.metalness=0.;
            m.roughness=.86;
            m.normal=normalize(m.normal+(u.view*vec4(carved,0.)).xyz);
            return without_sky(s,m,.48);
        }
        let sky=clamp(climate.sun.w,.0,1.);
        m.metalness=0.;
        m.roughness=select(.76,mix(.42,.9,weathered(s,s.color.rgb,true).a),finish==4u);
        m.emissive=vec3(0.);
        if finish==4u && s.color.r>.6 {
            // Brass that hands polish.
            let v=normalize(-s.view_position);
            let ray=normalize((transpose(u.view)*vec4(reflect(-v,m.normal),0.)).xyz);
            m.emissive=s.color.rgb*(.55*across(ray)+.30*evening()*vec3(.9,.6,.32));
            m.roughness=.34;
        }
        if finish==7u && fixture_angle(s.uv)==0. {
            m.emissive+=vec3(1.,.72,.38)*(.18+1.7*(1.-sky));
        }
        if finish==3u {
            // Reeded glass: the street in it, and behind it what is left of a lit
            // room, pulled apart sideways by each reed.
            let v=normalize(-s.view_position);
            let facing=abs(dot(v,m.normal));
            let ray=normalize((transpose(u.view)*vec4(reflect(-v,m.normal),0.)).xyz);
            let p=s.local_position;
            let bent=(fract(reeds)-.5)*near;
            let room=smoothstep(.30,.72,grains(vec3((p.x+p.z)*.8+.34*bent,p.y*.45,4.7),.31).x);
            let lamp=(.30+1.25*room)*(.45+.55*smoothstep(.7,2.0,p.y))*(1.-.45*near*smoothstep(.36,.5,abs(bent)));
            m.emissive=across(normalize(ray+vec3(.5*bent,0.,.5*bent)))*sheen(facing,2.4);
            m.emissive+=(vec3(.115,.100,.078)*sky+evening()*vec3(.86,.56,.30))*lamp;
            m.roughness=.10;
        }
        return m;
    }
    let finish=i32(round(s.uv.y));
    let truck=u.custom[0].x>1.5;
    let enclosed=u.custom[2].x>.1;
    // Undo pitch and roll to keep surface details on the body panels.
    var panel=s.local_position;
    if enclosed && (finish==1 || (finish>=3 && finish<=6)) {
        panel=vec3(panel.x,wheel_rotate(panel.yz,u.custom[1].z));
        let pivot=vec2(0.,.42);
        panel=vec3(wheel_rotate(panel.xy-pivot,-u.custom[1].y)+pivot,panel.z);
    }
    let view=normalize(-s.view_position);
    // Sample a continuous pressed crown across the two mirrored halves
    // of the bonnet and boot. The roof has a shallower arch of its own.
    if finish==1 && enclosed && !truck {
        let crown=.919-.0147*panel.x-.027*panel.x*panel.x-.051*abs(panel.z);
        let deck=(panel.x>.96 || panel.x< -1.33) && abs(panel.y-crown)<.014 && abs(panel.z)<.806;
        let cap=abs(panel.y-1.469)<.003 && abs(panel.z)<.55;
        if deck || cap {
            let dx=select(.0147+.054*panel.x,.074*(panel.x+.46),cap);
            let dz=select(.125,.21,cap)*panel.z;
            let slope=wheel_rotate(vec2(dx,1.),u.custom[1].y);
            let n=vec3(slope.x,wheel_rotate(vec2(slope.y,dz),-u.custom[1].z));
            m.normal=normalize((u.view*u.model*vec4(n,0.)).xyz);
        }
    }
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
        m.roughness=.14;
        m.metalness=.47;
        let h=select((panel.y-.889)/.501,(panel.y-1.284)/.788,truck);
        let seal=smoothstep(-.011,.035,h)*smoothstep(.006,.062,1.-h);
        let shade=1.-.58*smoothstep(.69,.96,h);
        let bend=abs(panel.z)*abs(panel.z);
        let sky=vec3(.235,.335,.388)*(.035+.965*daylight);
        // Dark laminated glass, reflected roofline, upper sun strip and
        // the faint outlines of the headrests behind the front windscreen.
        let band=smoothstep(.14,.86,h+.24*bend+.075*ray.x);
        let reflection=mix(environment*.36,sky*(.28+.72*band),roof);
        let forward=select(.985-.711*h,2.808-.254*h,truck);
        let screen=smoothstep(-.16,-.025,panel.x-forward);
        let eye=(transpose(u.model)*vec4(u.camera.xyz-s.position,0.)).xyz;
        let seat=select(-.135,1.555,truck);
        let through=panel-eye*clamp((panel.x-seat)/max(eye.x,.05),0.,1.);
        let rel=vec2(abs(through.z)-.37,through.y-select(1.158,1.786,truck));
        let head=length(max(abs(rel)-vec2(.074,.064),vec2(0.)));
        let back=length(max(abs(rel+vec2(0.,.325))-vec2(.119,.138),vec2(0.)));
        let chin=length((rel-vec2(.007,.027))*vec2(1.,.83));
        let driver=(1.-smoothstep(.092,.149,chin))*step(through.z,0.)*u.custom[2].y;
        let seat_back=1.-smoothstep(.035,.105,back);
        let chair=max(max(1.-smoothstep(.036,.074,head),seat_back),driver)*screen*select(1.,0.,u.custom[11].x>.5);
        let tint=vec3(.015,.036,.044)*(.095+.905*daylight)*(1.-.80*chair);
        m.emissive=(tint+reflection*(.39+.48*glare-.16*chair)+sun*.37)*shade*seal;
        // Rear demister filaments fade before they become subpixel noise.
        if !truck && panel.x<-.91 && abs(panel.z)<.566 {
            let wire=1.-smoothstep(.022,.076,abs(fract(10.*h)-.5));
            m.emissive+=vec3(.031,.016,.009)*wire*seal*(1.-smoothstep(4.,8.,length(s.view_position)));
        }
    } else if finish==4 {
        m.roughness=.16;
        m.metalness=.53;
        let live=u.custom[2].y;
        var light=s.color.rgb*(.036+.51*live);
        if enclosed && panel.y<1. {
            // A pair of recessed reflectors behind the same fluted lens.
            let size=select(vec2(.303,.112),vec2(.328,.156),truck);
            let centre=select(vec2(.54,.623),vec2(.711,.721),truck);
            let q=(vec2(abs(panel.z),panel.y)-centre)/size;
            let lens=vec2((abs(q.x)-.232)*3.97,q.y*2.28);
            let r=length(lens);
            let dish=(1.-smoothstep(.78,1.,r))*(.28+.66*abs(lens.y));
            let bulb=1.-smoothstep(.12,.41,r);
            let rib=.11*cos(q.x*105.)*(1.-smoothstep(4.,11.,length(s.view_position)));
            light=vec3(.79,.90,.97)*(.045+daylight*(.058+dish*.37))*(1.+rib);
            light+=vec3(1.,.894,.714)*live*(.11+bulb*.82+dish*.27)*(1.+2.3*(1.-daylight));
        }
        m.emissive=light;
    } else if finish==5 {
        m.roughness=.19;
        let stop=u.custom[1].w;
        let running=(.095+.12*(1.-daylight))*u.custom[2].y;
        let near=1.-smoothstep(4.,13.,length(s.view_position));
        let ribs=.94+near*.06*cos(panel.y*414.);
        var reflector=1.;
        if enclosed && panel.y<1. {
            let centre=select(vec2(.563,.651),vec2(.67,.629),truck);
            let q=(vec2(abs(panel.z),panel.y)-centre)/vec2(.34,.168);
            let r=length(vec2((abs(q.x)-.241)*4.21,q.y*2.13));
            reflector=mix(1.,.088+.94*(1.-smoothstep(.17,1.,r)),near);
        }
        m.emissive=vec3(.95,.018,.006)*(.052+(running+.84*stop)*reflector)*ribs;
        m.emissive+=vec3(.34,.116,.028)*stop*pow(reflector,5.);
    } else if finish==6 {
        m.roughness=.23;
        let blink=step(.0,sin(climate.field.x*7.25))*step(.16,abs(u.custom[0].w));
        let side=step(.0,-panel.z*u.custom[0].w);
        m.emissive=vec3(1.,.294,.018)*(.12+blink*.87*side);
    } else if finish==7 {
        m.emissive+=s.color.rgb*(.68-.22*daylight);
    } else if finish==8 {
        m.emissive=vec3(.93,.94,.99)*select(.064,1.,u.custom[2].w<0.);
    } else if finish==9 {
        m.emissive=vec3(.01);
        m.roughness=.39;
    } else if finish==10 {
        // Clearance lamps are steady. Only the indicators flash.
        m.emissive=vec3(1.,.263,.013)*(.125+(.051+.36*(1.-daylight))*u.custom[2].y);
    }
    if finish==11 {
        m.emissive=vec3(1.,.035,.012)*(.015+.91*u.custom[1].w);
    }
    if finish==13 {
        m.roughness=.56;
        m.metalness=.43;
        m.emissive=vec3(.003);
    } else if finish==14 {
        m.roughness=.21;
        m.metalness=.28;
        m.emissive=vec3(.164,.019,.011);
    }
    if finish==12 {
        m.roughness=.87-.24*wet;
        m.metalness=.02;
        m.emissive=vec3(.003);
    }
    if u.custom[8].w>.5 {
        let wear=panel_wear(panel);
        if finish==3 && wear>.34 {
            // A star-shaped fracture branches across the struck pane.
            let d=vec2(select(panel.x,panel.z,abs(panel.x)>.6*u.custom[8].x),panel.y);
            let q=d-vec2(.27*sign(d.x),select(1.04,1.65,truck));
            let r=length(q);
            let a=atan2(q.y,q.x);
            let crack=abs(sin(6.*a+sin(3.*a)+.32*sin(55.*r+2.4*a)));
            let rings=abs(sin(45.*r+1.2*sin(7.*a)));
            let lines=min(crack,rings+.16*step(.13,r));
            let silk=(1.-smoothstep(.012,.067,lines))*(1.-smoothstep(.05,.55*wear,r));
            m.emissive+=vec3(.64,.72,.79)*silk;
            m.roughness+=.25*silk;
        }
        if finish>=4 && finish<=6 {
            m.emissive*=1.-.96*smoothstep(.54,.78,wear);
        }
        if finish==1 {m.roughness+=.33*wear;}
    }
    return without_sky(s,m,.48);
}

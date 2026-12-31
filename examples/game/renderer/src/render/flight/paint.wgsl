fn wheelRubber(q:vec2<f32>,aa:f32)->vec3<f32>{
    let side=abs(q.x);
    let contact=1.-smoothstep(.197,.268,side);
    let lip=stripe(side-.265,.012,aa);
    let split=stripe(repeatLine(q.x*7.42),.074,aa*6.4);
    let lettering=stripe(repeatLine(q.y*87.),.17,aa*8.1)*stripe(side-.322,.006,aa);
    let grains=value2(q*vec2(122.,560.));
    let grooves=split*.74*contact+.395*lip;
    return vec3(.126,.138,.145)*(.785+.364*contact+.13*grains-grooves+.178*lettering);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let tag=i32(round(s.uv.x));
    let tail=u32(u.custom[0].x);
    let st=flight.craft[tail-1u];
    let heli=(tail%2u)==1u;
    let local=s.local_position;
    let p=s.position;
    let view=normalize(u.camera.xyz-p);
    let aa=clamp(.48*length(fwidth(local)),.00023,.23);
    let painted=(tag<=3 || tag==17 || tag==18 || tag==11 || tag==26);
    var surface=Finish(flightNormal(s),1.,.49);
    if painted && aa<.08 {
        surface=sheetFinish(local,s.local_normal,surface.n,aa);
    }
    let n=surface.n;
    var shadow=sunlit(p,n)*cloudShadow(p)*ridgeLight(p).x;
    if heli && st.engine.z>.434 {
        shadow*=rotorShade(aircraftFrame(p-st.site.xyz,st),aircraftFrame(SUN,st),st);
    }
    let cosine=clamp(dot(n,view),0.,1.);
    let incident=reflect(-view,n);
    let reflection=reflectSky(incident);
    let dotSun=clamp(dot(SUN,n),0.,1.);
    let glint=clamp(dot(incident,SUN),.0,1.);
    let fresnel=pow(1.-cosine,4.7);
    let alt=tail>2u;
    let hazard=st.rotor.z==6.;
    let cobalt=select(vec3(.069,.209,.294),vec3(.125,.267,.377),alt);
    let blaze=select(vec3(.921,.316,.072),vec3(.896,.616,.091),alt);
    var rgb=s.color.rgb;
    if tag==0 {
        let door=smoothstep(.012,.344,st.air.w);
        return vec4(rgb*mix(.23,1.126,door),1.);
    }
    if tag==19 || (tag>=20 && tag<26) || tag==28 || tag==38 {
        var panel=vec3(0.);
        if tag==19 {panel=navigation(s.uv1,st,f32(tail)==flight.clock.z);}
        else if tag==28 {panel=standbyCompass(-s.uv1,st);}
        else if tag==38 {panel=annunciator(s.uv1,st,heli);}
        else {
            panel=flightDial(-s.uv1,tag-20,st,heli);
            let radial=length(s.uv1);
            panel*=1.-.47*smoothstep(.81,1.,radial);
            panel+=vec3(.114,.136,.145)*stripe(radial-.963,.018,.018);
        }
        let glint=stripe(s.uv1.x-.51*s.uv1.y-.527,.073,.321);
        let lens=reflection*vec3(.087,.12,.164)*(.391+fresnel+glint*.532);
        // White type warms under the instrument hood. The navigation
        // display is emissive, so it needs only the night dimmer.
        let tint=select(vec3(1.,.807,.548),vec3(.719,.859,.843),tag==19 || tag==38);
        let electric=select(.186,.922,st.rotor.z>=2. && st.rotor.z<=4.);
        return vec4(panel*mix(vec3(1.),tint*electric,flight.light.x)+lens,1.);
    }
    if tag==37 {
        let q=vec2(abs(s.uv1.x),-s.uv1.y);
        let vee=stripe(q.y-1.42*q.x+.386,.113,.042)*step(q.x,.51);
        let bars=stripe(abs(q.y-.181)-.121,.069,.025)*stripe(q.x-.528,.301,.039);
        return vec4(mix(vec3(.086,.149,.202),vec3(.994,.713,.236),max(vee,bars)),1.);
    }
    if tag>=12 && tag<=15 {
        let powered=st.engine.z>.015 && !hazard;
        let light=select(.33+.43*dotSun*shadow,1.16,powered);
        let pulse=beacon(flight.clock.x*5.2+f32(tail));
        let blink=select(1.,.34+1.54*pulse,tag==15 && powered);
        let lens=reflection*(fresnel*.57+pow(glint,48.)*.716);
        let core=select(.0, .24, powered);
        return vec4(veil(rgb*(light*blink+core)+lens,p),1.);
    }
    var gloss=.038;
    var smoothness=68.;
    if tag==35 {
        let stitch=repeatLine(local.x*102.);
        let shut=stripe(repeatLine(local.x*3.42),.018,aa*2.);
        let cloth=(spark(floor((local.xy+local.z)*517.))-.5)*.066;
        let lint=value2(local.xy*vec2(8.61,16.3))-.5;
        let seam=stripe(local.y-1.186,.012,aa);
        let french=stripe(abs(local.y-1.186)-.009,.0016,aa)*stripe(stitch,.38,.089);
        let hide=mix(vec3(.302,.35,.363),vec3(.125,.156,.181),smoothstep(1.143,1.211,local.y));
        rgb=hide*(1.-.39*seam-.095*shut)+.255*french+cloth+lint*.022;
        gloss=.017;
    }
    if tag==36 {
        let fine=spark(floor(local.yz*741.));
        let etched=repeatLine((local.z-.088)/.06);
        let label=stripe(abs(local.y-select(1.218,1.242,!heli)+.174),.004,aa)
            *stripe(etched,.247,aa*8.)*(.58+.42*stripe(repeatLine(local.z*371.),.34,.1));
        let grain=vec3(.192,.236,.265)*(.882+.133*fine);
        let socket=1.-smoothstep(.014,.071,abs(local.y-1.007));
        let worn=smoothstep(.462,.872,value2(local.yz*13.81));
        rgb=grain*(1.-.126*socket+.06*worn)+label*.462;
        gloss=.057;
        smoothness=37.;
    }
    if tag==39 {
        rgb=wheelRubber(s.uv1,aa);
        gloss=.021;
        smoothness=23.;
    }
    if tag==9 {
        let vent=repeatLine(local.y*38.);
        rgb*=.52+smoothstep(.21,.46,vent)*.86;
    }
    if tag==10 || tag==4 {
        rgb+=(spark(floor((local.xy+local.z)*627.))-.5)*.036;
        gloss=.016;
        smoothness=24.;
    }
    if tag==5 || tag==6 {
        gloss=select(.27,.087,tag==6);
        smoothness=select(82.,45.,tag==6);
        rgb*=.74;
    }
    if tag==27 {
        // Oxidation strips along the tailpipe, with brushed tool marks.
        let x=s.uv1.x;
        let scale=value2(vec2(x*19.,local.y*33.+local.z*22.));
        let heat=smoothstep(.145,.39,x+.041*(scale-.5));
        let fine=1.-smoothstep(.0009,.006,aa);
        let brushed=fine*(spark(floor(vec2(x*1582.,local.y*31.)))-.5);
        let warmth=mix(vec3(.57,.55,.499),vec3(.501,.35,.215),smoothstep(.0,.53,heat));
        rgb=mix(warmth,vec3(.194,.215,.273),smoothstep(.35,.98,heat))*(.716+.27*scale+.16*brushed);
        gloss=.302+.067*brushed;
        smoothness=124.;
    }
    if painted {
        gloss=.083;
        smoothness=122.;
        if tag==2 || tag==18 {rgb=blaze;}
        if tag==17 {rgb=cobalt;}
        if alt && tag==18 {rgb=vec3(.064,.35,.443);}
        if tag==26 {
            // The livery is painted directly on the hull. The bands
            // run uninterrupted across both the door and the tail cone.
            let along=smoothstep(0.,4.8,-local.x);
            let line=local.y-(1.085+.313*along+.043*local.x*step(0.,local.x));
            let width=mix(.115,.013,along);
            let secondary=width+.052-.035*along;
            rgb=mix(rgb,cobalt,stripe(line,width,aa));
            rgb=mix(rgb,blaze,stripe(line+secondary,.024-.012*along,aa));
            rgb=mix(rgb,cobalt,stripe(line+secondary+.049-.024*along,.009,aa));
            if local.x< -1.6 && local.x> -3. && abs(local.z)>.23 {
                let q=vec2((local.x+2.25)*sign(local.z),local.y-1.50);
                let id=array<u32,5>(0x99ddbb9u,0x9996999u,0u,0x999f111u,select(0xf11e88fu,0xf11e11fu,alt));
                let mark=inscription(q,.208,id,aa);
                rgb=mix(rgb,vec3(.058,.134,.177),mark);
            }
        }
        if heli && tag==18 {
            let slash=local.x+local.y*.456+1.41;
            rgb=mix(rgb,vec3(.955,.923,.819),stripe(slash,.132,aa)+stripe(slash+.229,.026,aa));
            rgb=mix(rgb,cobalt,stripe(slash-.225,.055,aa));
        }
        if !heli && abs(local.z)>.71 && local.y>2.1 {
            // Spanwise inspection plates, overlapping leading edge skin,
            // rib seams and access screws catch the light across the wing.
            let span=abs(local.z);
            let spanFace=smoothstep(.54,.9,abs(n.y));
            let edge=.796-.0733*max(0.,span-2.12);
            let rib=repeatLine((span-.19)*1.58)*.6329;
            let seam=stripe(rib,.004,aa);
            let lap=stripe(local.x-edge,.005,aa);
            let pad=length(vec2((local.x-.242),repeatLine((span-.174)*.582)*1.718));
            let access=stripe(pad-.093,.004,aa);
            let patchwork=(.131*seam+.238*lap+.312*access)*(1.-smoothstep(.008,.049,aa));
            rgb*=1.-spanFace*(patchwork+.033*smoothstep(edge-.015,edge+.014,local.x));
            rgb*=.994+.035*(spark(floor(local.xz*vec2(1.684,1.58)))-.47);
            gloss+=.019;
        }
        // Slipstream streaks behind the exhausts and collected dirt by
        // the wheel wells. The intact livery stays visible through the patina.
        let trail=select(1.55,-2.16,heli)-local.x;
        let exit=select(1.029,2.191,heli)-max(0.,trail)*.09;
        let soot=exp(-abs(local.y-exit)*7.9)*smoothstep(.0,.21,trail)
            *(1.-smoothstep(.24,2.61,trail));
        let belly=1.-smoothstep(.298,1.07,local.y);
        let dust=value2(vec2(local.x*4.12,local.y*52.1)+abs(local.z)*7.1);
        let grime=(.42*soot+.172*belly)*(.42+.93*dust);
        let oil=st.systems.y*smoothstep(-1.1,.64,local.x)*(.22+.37*dust);
        rgb*=surface.pigment*(1.-grime-oil);
        gloss=(.048+.067*surface.polish)*(1.-grime);
        smoothness=67.+169.*surface.polish;
        if flight.track.w>0. {
            let exposed=smoothstep(-.29,.76,n.y+s.local_normal.x*.5);
            let wet=exposed*rainAt(st.site.xz*vec2(1.,-1.));
            gloss+=.121*wet;
            rgb*=1.-.18*wet;
            smoothness+=91.*wet;
        }
    }
    var result=finishCoat(p,n,view,rgb,gloss,smoothness,shadow,reflection,fresnel,glint);
    // Contact occlusion around the skid, belly and the wing root.
    let upper=smoothstep(1.23,2.45,local.y);
    let underside=.68+.32*smoothstep(-.11,.93,local.y+.12*n.y);
    let span=1.-smoothstep(.55,1.2,abs(local.z));
    let root=smoothstep(-.49,.65,local.x+1.)*(1.-smoothstep(.59,1.81,local.x));
    let cavity=1.-.285*span*root*(1.-max(dotSun*shadow,upper));
    result*=underside*cavity;
    if flight.light.x>0. {
        var light=vec3(0.);
        let shade=stepLight(aircraftFrame(p-st.site.xyz,st),heli,st.air.w);
        light+=shade*vec3(1.,.672,.357)*(rgb+.269);
        let dash=local-vec3(select(.775,1.195,heli),1.219,.169);
        let coaming=exp(-dot(dash*dash,vec3(33.,42.,4.)));
        let instruments=vec3(.741,.291,.106)*coaming;
        let reading=exp(-dot(dash*dash,vec3(14.,24.,23.)));
        let screen=vec3(.059,.372,.526)*reading;
        light+=(instruments+screen)*(rgb+.037)*select(.07,.92,st.rotor.z>=2. && st.rotor.z<=4.);
        result+=light*flight.light.x;
    }
    if hazard {
        let hot=engineVent(st,heli)-p;
        let reach=1./(1.+dot(hot,hot));
        result*=.83-.58*reach;
        result+=vec3(1.,.306,.047)*reach*combustion(st)*(.36+rgb);
    }
    return vec4(veil(compress(result),p),1.);
}

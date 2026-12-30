// A small screen-facing halo sits on each lens. Keep the cards in
// aircraft space so the airframe and other aircraft still occlude them.
fn lensCard(at:vec3<f32>,n:vec3<f32>,lamp:f32,st:AirframeState)->vec3<f32>{
    if st.engine.z<.015 {return at;}
    let camera=aircraftFrame(u.camera.xyz-st.site.xyz,st);
    let look=camera-at;
    let d=length(look);
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let offset=right*sign(n.x)+up*sign(n.y);
    let width=select(.324,.691,lamp==42.)+min(1.5,.016*d);
    return at+aircraftFrame(offset,st)*width+look*(.078/max(.1,d));
}

fn beacon(phase:f32)->f32{
    return mix(pow(max(0.,cos(phase)),22.),.259,flight.clock.y);
}

fn glow(s:VertexOut,tint:vec3<f32>,st:AirframeState,tail:u32)->vec4<f32>{
    if st.engine.z<.015 || (f32(tail)==flight.clock.z && flight.clock.w>.5){discard;}
    let ray=u.camera.xyz-s.position;
    let distance=length(ray);
    let direction=aircraftFrame(ray/max(distance,.001),st);
    let landing=s.uv.x==42.;
    let flash=s.uv.x==43.;
    let pulse=beacon(flight.clock.x*5.2+f32(tail));
    let beam=smoothstep(.622,.987,direction.x-.208*direction.y);
    let source=select(select(.364,.079+.876*pulse,flash),beam,landing);
    let fade=1.-smoothstep(151.,781.,distance);
    let q=s.uv1;
    let r=dot(q,q);
    let core=exp(-r*43.);
    let halo=exp(-r*5.2);
    let star=exp(-abs(q.x)*4.6-abs(q.y)*45.);
    let alpha=(1.5*core+.39*halo+.47*star)*source*fade*smoothstep(.014,.093,st.engine.z);
    let lens=tint+core*vec3(.372,.307,.256);
    return vec4(lens,min(alpha,.958));
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let tail=u32(u.custom[0].x);
    if tail>0u && tail%2u==1u && uv.y>0. {
        return bladeMotion(p,uv.y,flight.craft[tail-1u]);
    }
    if tail>0u && tail%2u==0u && abs(p.z)>2.1 && p.y>2.02 {
        // Cantilever beyond the lift strut. The lamp, tip fairing and
        // aileron share the same deflection as the loaded spar.
        let st=flight.craft[tail-1u];
        let span=clamp((abs(p.z)-2.1)/3.4,0.,1.);
        let load=smoothstep(.0,1.4,st.site.y-st.air.z)*smoothstep(7.,22.,st.flow.z);
        let vibration=sin(flight.clock.x*31.+p.z)*st.systems.w*(1.-flight.clock.y);
        let bend=.075*load*(1.+abs(st.engine.y))+.064*vibration-.16*st.systems.y;
        let flex=p+vec3(0.,span*span*(bend-.028),0.);
        if uv.x>=40. {return lensCard(flex,n,uv.x,st);}
        return flex;
    }
    if uv.x>=40. {return lensCard(p,n,uv.x,flight.craft[tail-1u]);}
    // Under load the articulated blades rise from the rotating
    // cuffs. Bend the swept surface in hub space with the same power.
    if uv.x==16. && p.y>2.86 && (u32(u.custom[0].x)%2u)==1u {
        let fan=flight.craft[u32(u.custom[0].x)-1u];
        let span=p.xz+vec2(.18,0.);
        let flap=.011*dot(span,vec2(-fan.engine.x,fan.engine.y));
        return p+vec3(0.,rotorCone(fan)*length(span)/5.19+flap,0.);
    }
    if uv.x==32. {
        let k=uv.y;
        let t=clockTime()*4.8-k*3.;
        return p+vec3(.025*sin(t*.37),.037*sin(t)-.035*k,.043*cos(t*.66))*k;
    }
    return p;
}
fn reflectSky(d:vec3<f32>)->vec3<f32>{
    let sea=mix(vec3(.13,.15,.151),vec3(.261,.329,.346),smoothstep(-1.,0.,d.y));
    let sky=mirroredSky(u.camera.xyz,d);
    return mix(sea,sky,smoothstep(-.13,.068,d.y));
}
// Low-frequency environment for the curved canopy. Use the aircraft's
// position to reflect the local waterline and colours in the lower panes.
fn canopyLight(p:vec3<f32>,ray:vec3<f32>,sky:vec3<f32>,st:AirframeState)->vec3<f32>{
    let h=clamp(p.y-st.air.z,.1,230.);
    let projected=p.xz+ray.xz*(h/max(.107,-ray.y));
    let xy=projected*vec2(1.,-1.);
    let rise=chartHeight(xy);
    let wave=value2(xy*.064);
    let tarmac=(all(abs(xy-vec2(180.,0.))<vec2(224.,18.)) ||
        all(abs(xy-vec2(2340.,0.))<vec2(276.,21.)) ||
        all(abs(xy-vec2(603.,510.))<vec2(10.,174.)) ||
        all(abs(xy-vec2(-8334.,864.))<vec2(216.,10.)) ||
        all(abs(xy-vec2(-16326.,1620.))<vec2(360.,12.)) ||
        all(abs(xy-vec2(-16320.,1690.))<vec2(94.,22.)));
    let water=mix(vec3(.084,.193,.261),vec3(.404,.56,.606),.31+.47*wave);
    let grass=mix(vec3(.104,.153,.109),vec3(.248,.284,.151),wave);
    let ground=select(grass,vec3(.298,.312,.333)*(.81+.39*wave),tarmac);
    let below=mix(water,ground,smoothstep(-4.4,-2.,rise));
    let shore=1.-smoothstep(-.166,.07,ray.y);
    let edge=mix(sky,below,shore*.89);
    let land=chartHeight((p.xz+ray.xz*395.)*vec2(1.,-1.));
    let woods=1.-smoothstep(land-6.,land+11.,p.y+ray.y*395.);
    let dark=vec3(.092,.166,.185)+.028*wave;
    return mix(edge,dark,woods*(1.-shore)*.674);
}

// Sweep a blade's real chord over the shutter interval in rotor space.
// Vary the leading edge, white band and painted tip separately. Phase is
// measured against the rotating cuffs, including during spool-down.
fn rotorExposure(s:VertexOut,st:AirframeState,heli:bool)->vec4<f32>{
    let tail=heli && s.local_position.y<2.86;
    let main=heli && !tail;
    let q=s.uv1;
    let r=length(q);
    let rate=select(1.,5.,tail);
    let blades=select(3.,4.,main);
    let clock=select(.56-1.570796,select(-.4,3.141593,tail),heli);
    let angle=atan2(q.y,q.x+.00001)-rate*st.rotor.x-clock;
    let line=repeatLine((angle-.06*smoothstep(.94,1.,r))*blades/TAU_F)*TAU_F/blades;
    let chord=select(select(.057,.081,tail),.027,main)/max(r,.156);
    let blur=select(.69,.233,main)*st.engine.z+.006;
    let span=clamp(min(chord,blur)*2.,.006,1.5);
    let streak=1.-smoothstep(abs(blur-chord),abs(blur-chord)+span,line);
    let near=1.-smoothstep(0.,chord+.18*blur,line);
    let trailing=1.-smoothstep(.0,.58,line);
    let grazing=1.-abs(dot(flightNormal(s),normalize(u.camera.xyz-s.position)));
    let tip=smoothstep(select(.912,.953,main),select(.925,.963,main),r);
    let band=stripe(r-select(select(.829,.873,tail),.877,main),select(.021,.011,main),.009);
    let rim=stripe(r-.990,.005,.009);
    let mask=smoothstep(select(.109,.138,main),select(.146,.147,main),r);
    let edge=(.032*tip+.034*band+.037*rim)*(.451+.65*streak);
    let solid=select(.134,.199,main);
    let exposure=mix(solid,.73,clamp(.45*chord/blur,0.,1.));
    let shutter=.012+streak*exposure+near*.183+trailing*.068+.106*(1.-r);
    let opacity=mask*(shutter+edge)*(.94+.26*grazing);
    let n=flightNormal(s);
    let glint=clamp(dot(normalize(u.camera.xyz-s.position),reflect(-SUN,n)),0.,1.);
    let ink=mix(vec3(.035,.059,.078),vec3(.205,.267,.323),.22+.51*grazing);
    let flash=GOLD*(pow(glint,83.)+.126*near*streak);
    let color=mix(ink,vec3(.934,.949,.874),band*.873);
    let gold=mix(color,select(vec3(.98,.363,.105),vec3(1.,.69,.108),!tail),tip*.911);
    let cabin=flight.clock.w>.5 && flight.clock.z==u.custom[0].x;
    return vec4(gold+flash,clamp(opacity*select(1.,.469,cabin),0.,.948));
}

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
    let st=flight.craft[max(1u,tail)-1u];
    let heli=(tail%2u)==1u;
    let local=s.local_position;
    let p=s.position;
    let view=normalize(u.camera.xyz-p);
    let aa=clamp(.48*length(fwidth(local)),.00023,.23);
    if tag>=40 {return glow(s,s.color.rgb,st,tail);}
    let painted=tail>0u && (tag<=3 || tag==17 || tag==18 || tag==11 || tag==26);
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
    let hazard=tail>0u && st.rotor.z==6.;
    let cobalt=select(vec3(.069,.209,.294),vec3(.125,.267,.377),alt);
    let blaze=select(vec3(.921,.316,.072),vec3(.896,.616,.091),alt);
    var rgb=s.color.rgb;
    if tag==16{return rotorExposure(s,st,heli);}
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
        return vec4(panel+lens,1.);
    }
    if tag==37 {
        let q=vec2(abs(s.uv1.x),-s.uv1.y);
        let vee=stripe(q.y-1.42*q.x+.386,.113,.042)*step(q.x,.51);
        let bars=stripe(abs(q.y-.181)-.121,.069,.025)*stripe(q.x-.528,.301,.039);
        return vec4(mix(vec3(.086,.149,.202),vec3(.994,.713,.236),max(vee,bars)),1.);
    }
    if tag==8 {
        let inside=flight.clock.z==f32(tail) && flight.clock.w>0.;
        let gradient=smoothstep(.91,2.2,local.y);
        let terrain=canopyLight(p,incident,reflection,st);
        let scene=apronReflection(p,incident,terrain);
        let color=scene*vec3(.743,.921,1.)*(.915+gradient*.31);
        let optical=pow(1.-cosine,3.7);
        let outer=mix(vec3(.024,.072,.089),color,.59+.357*optical);
        let haze=pow(glint,43.)*.165*shadow;
        let film=coating(vec2(local.x+local.z*.39,local.y)*vec2(.745,.51));
        let dust=(film.w-.5)*.109*(1.-smoothstep(.002,.008,aa));
        let highlight=pow(glint,243.)*.78*shadow+haze+max(0.,dust);
        let alpha=select(.41+optical*.566,.022+.116*fresnel,inside);
        let dry=vec4(veil(outer+GOLD*highlight,p),alpha);
        return glazing(dry,s,st,heli,aa);
    }
    if tag==33 {
        let frame=1.-smoothstep(.73,.99,max(abs(s.uv1.y),abs(s.uv1.x)));
        let tint=mix(vec3(.016,.034,.042),reflection*vec3(.417,.509,.594),.543+.326*fresnel+.136*frame);
        let interior=1.-.17*stripe(repeatLine(local.y*2.6),.044,aa*2.6);
        return vec4(veil((tint+GOLD*pow(glint,89.)*.103)*interior,p),1.);
    }
    if tag==34 {
        let tape=pow(max(0.,dot(view,SUN)),15.);
        return vec4(veil(rgb*(.89+.29*dotSun*shadow+.324*tape),p),1.);
    }
    if tag>=12 && tag<=15 {
        let powered=tail==0u || st.engine.z>.015;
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
    if tag==29 {
        // Shop and hall walls. Windows use the measured bay count of
        // each wall. Stamp the brick courses and span the reveals in
        // metres so a change in lot width doesn't stretch the material.
        let wall=select(p.x,p.z,abs(n.x)>.57);
        let y=s.uv1.y;
        let above=y>3.02;
        let bay=s.uv1.x;
        let q=vec2((fract(bay)-.5)*2.27,fract(y/3.12)*3.12-1.55);
        let pane=select(vec2(.869,1.064),vec2(.563,.851),above);
        let edge=abs(q)-pane;
        let dist=max(edge.x,edge.y);
        let seam=vec2(wall/.358+.5*floor(y/.153),y/.153);
        let mortar=stripe(min(repeatLine(seam.x),repeatLine(seam.y)),.039,aa*4.1);
        let stone=(spark(floor(seam))-.51)*.154-.216*mortar;
        let variation=(value2(vec2(wall*.66,y*.083))-.47)*.206;
        let masonry=rgb*(.91+variation+stone*(1.-smoothstep(.02,.132,aa)));
        let sash=max(stripe(q.x,.025,aa),stripe(q.y-.247,.031,aa));
        let reveal=stripe(dist-.052,.099,aa);
        let lintel=stripe(q.y+pane.y+.09,.074,aa)*stripe(q.x,pane.x+.148,aa);
        let bayId=floor(vec2(bay+wall*.001,y/3.12));
        let blinds=spark(bayId+floor(p.xz*.02));
        let sky=reflection*vec3(.254,.349,.435);
        let inside=mix(vec3(.057,.066,.07),vec3(.474,.358,.24),
            step(.67,blinds)*smoothstep(.42,.743,blinds+q.y*.28));
        let paneLight=mix(inside,sky,.32+.57*fresnel);
        let trim=mix(masonry,vec3(.218,.185,.153),reveal);
        let detail=mix(trim,mix(paneLight,vec3(.376,.314,.267),sash),
            1.-smoothstep(-aa,aa,dist));
        rgb=mix(masonry*.736,mix(detail,vec3(.673,.593,.487),lintel),
            1.-smoothstep(.163,.48,aa));
        gloss=mix(.121,.021,smoothstep(-aa,aa,dist));
    }
    if tag==30 {
        let horizontal=select(p.x,p.z,abs(n.x)>.6);
        let side=select(horizontal,p.z,abs(n.y)>.71);
        let close=1.-smoothstep(.035,.132,aa);
        let corrugation=cos(side*36.7)*close;
        let lap=stripe(repeatLine(side*.487),.006,aa*.487);
        let weathering=billow(vec2(side*2.17,p.y*.249));
        let rain=smoothstep(.474,.729,weathering);
        let land=select(select(0.,18.,p.x>550.),24.,p.x>1900.);
        let localY=p.y-select(land,select(9.,16.,p.x< -14000.),p.x< -7500.);
        let edge=1.-smoothstep(.25,2.,localY+.65*(weathering-.543));
        let stain=rain*edge;
        let slope=.919+.068*corrugation-.046*corrugation*corrugation-.17*lap*close;
        rgb*=slope+.119*(weathering-.45)-.261*edge;
        rgb=mix(rgb,rgb*vec3(.742,.52,.33),stain);
        gloss=.061;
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
    let ground=mix(vec3(.425,.408,.391),vec3(.62,.714,.804),n.y*.5+.5);
    let skylight=ground*(.835+.165*shadow);
    let direct=vec3(.763,.628,.436)*dotSun*shadow;
    let spec=gloss*(.76+fresnel*5.191);
    let lobe=gloss*(pow(glint,11.)*.99+pow(glint,smoothness)*5.7+pow(glint,531.)*4.45);
    let reflected=mix(rgb*(skylight+direct),reflection*1.27,clamp(spec,0.,.83));
    var result=reflected+lobe*vec3(1.,.921,.759)*shadow;
    if tail>0u {
        // Contact occlusion around the skid, belly and the wing root.
        let upper=smoothstep(1.23,2.45,local.y);
        let underside=.68+.32*smoothstep(-.11,.93,local.y+.12*n.y);
        let span=1.-smoothstep(.55,1.2,abs(local.z));
        let root=smoothstep(-.49,.65,local.x+1.)*(1.-smoothstep(.59,1.81,local.x));
        let cavity=1.-.285*span*root*(1.-max(dotSun*shadow,upper));
        result*=underside*cavity;
    }
    if hazard {result*=.4;}
    if tag==31 {result*=.79+.36*value2(p.xy+vec2(p.z));}
    // Compressed shoulder on clearcoat and bare metal.
    let bright=max(result-.85,vec3(0.));
    result=min(result,vec3(.85))+bright/(1.+bright*5.);
    return vec4(veil(result,p),1.);
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if uv.x==32. {
        let k=max(0.,p.x-48.);
        let t=clockTime()*4.8-k*3.;
        return p+vec3(0.,.024*sin(t),.045*cos(t*.66))*k;
    }
    return p;
}
fn reflectSky(d:vec3<f32>)->vec3<f32>{
    let sea=mix(vec3(.13,.15,.151),vec3(.261,.329,.346),smoothstep(-1.,0.,d.y));
    let sky=mirroredSky(u.camera.xyz,d);
    return mix(sea,sky,smoothstep(-.13,.068,d.y));
}
fn rotorExposure(s:VertexOut,st:AirframeState,heli:bool)->vec4<f32>{
    let tail=heli && s.local_position.y<2.86;
    let q=s.uv1;
    let r=length(q);
    let rate=select(1.,5.,tail);
    let blades=select(3.,4.,heli);
    let theta=atan2(q.y,q.x+.0001)+rate*st.rotor.x;
    let line=repeatLine(theta*blades/TAU_F);
    let near=1.-smoothstep(.05,.245,line);
    let streak=1.-smoothstep(.0,.47,line);
    let turbine=heli && !tail;
    let rimBand=smoothstep(.84,.974,r);
    let edge=stripe(r-.953,.011,.012)+stripe(r-.882,.009,.015);
    let up=smoothstep(.022,.18,r);
    let opacity=up*(.037+.086*streak+.151*near+.207*edge+.132*(1.-r)+rimBand*.016);
    let inner=select(vec3(.088,.114,.132),vec3(.041,.059,.067),turbine);
    let rgb=mix(inner,vec3(.90,.686,.28),edge*(.72+.28*streak));
    return vec4(rgb,opacity*select(.82,1.,heli));
}

// Thin metal joints with screw heads across each side of the overlap.
fn skinDetail(p:vec3<f32>,n:vec3<f32>,aa:f32)->f32{
    let q=select(p.xy,p.xz,abs(n.y)>.59);
    let seam=repeatLine((q.x+.061)*1.319)*.758;
    let lap=repeatLine((q.y+.152)*1.926)*.519;
    let pin=length(vec2(seam-.024,repeatLine(q.y*10.6)*.0943));
    let joint=stripe(min(lap,seam),.0021,aa)*.216;
    let rivet=stripe(pin,.0068,aa)*.285-stripe(pin,.0038,aa)*.311;
    let faded=1.-smoothstep(.004,.013,aa);
    return (joint+rivet)*faded;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let tag=i32(round(s.uv.x));
    let tail=u32(u.custom[0].x);
    let st=flight.craft[max(1u,tail)-1u];
    let heli=(tail%2u)==1u;
    let local=s.local_position;
    let p=s.position;
    let view=normalize(u.camera.xyz-p);
    let n=flightNormal(s);
    let aa=clamp(.48*length(fwidth(local)),.00023,.23);
    let shadow=sunlit(p,n)*cloudShadow(p);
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
    if tag==19{return vec4(navigation(s.uv1,st),1.);}
    if tag>=20 && tag<26{return vec4(flightDial(-s.uv1,tag-20,st),1.);}
    if tag==8 {
        let inside=flight.clock.z==f32(tail) && flight.clock.w>0.;
        let gradient=smoothstep(.91,2.2,local.y);
        let color=reflection*vec3(.654,.862,1.)*(.782+gradient*.36);
        let outer=mix(vec3(.017,.051,.076),color,.46+.53*fresnel);
        let highlight=pow(glint,167.)*.78*shadow;
        let alpha=select(.492+fresnel*.44,.039+.113*fresnel,inside);
        return vec4(veil(outer+GOLD*highlight,p),alpha);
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
        let light=select(.43,1.16,tail==0u || st.engine.z>.015);
        let pulse=pow(max(0.,cos(flight.clock.x*5.2+f32(tail))),22.);
        let beacon=select(1.,.34+1.54*pulse,tag==15);
        return vec4(veil(rgb*light*beacon+rgb*.34,p),1.);
    }
    var gloss=.038;
    var smoothness=68.;
    if tag==30 {
        let horizontal=select(p.x,p.z,abs(n.x)>.6);
        let side=select(horizontal,p.z,abs(n.y)>.71);
        let close=1.-smoothstep(.035,.132,aa);
        let corrugation=cos(side*36.7)*close;
        let lap=stripe(repeatLine(side*.487),.006,aa*.487);
        let weathering=billow(vec2(side*2.17,p.y*.249));
        let rain=smoothstep(.474,.729,weathering);
        let localY=p.y-select(select(0.,18.,p.x>550.),24.,p.x>1900.);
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
    if tail>0u && (tag<=3 || tag==17 || tag==18 || tag==11 || tag==26) {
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
        let joints=skinDetail(local,s.local_normal,aa);
        rgb*=1.-joints;
        let grime=value2(vec2(local.x*18.,local.y*1.79)+local.z*4.);
        rgb*=.985+grime*.029;
    }
    let ground=mix(vec3(.425,.408,.391),vec3(.62,.714,.804),n.y*.5+.5);
    let skylight=ground*(.835+.165*shadow);
    let direct=vec3(.763,.628,.436)*dotSun*shadow;
    let spec=gloss*(.67+fresnel*4.3);
    let lobe=gloss*(pow(glint,11.)*.99+pow(glint,smoothness)*5.7+pow(glint,531.)*4.45);
    let reflected=mix(rgb*(skylight+direct),reflection*1.17,clamp(spec,0.,.83));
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

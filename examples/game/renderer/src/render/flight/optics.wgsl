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
    let edge=mix(sky,below*flight.light.yzw,shore*.89);
    let land=chartHeight((p.xz+ray.xz*395.)*vec2(1.,-1.));
    let woods=1.-smoothstep(land-6.,land+11.,p.y+ray.y*395.);
    let dark=vec3(.092,.166,.185)+.028*wave;
    return mix(edge,dark*flight.light.yzw,woods*(1.-shore)*.674);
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
    return vec4((gold+flash)*flight.light.yzw,clamp(opacity*select(1.,.469,cabin),0.,.948));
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
    if tag==16{return rotorExposure(s,st,heli);}
    let n=flightNormal(s);
    var shadow=sunlit(p,n)*cloudShadow(p)*ridgeLight(p).x;
    if heli && st.engine.z>.434 {
        shadow*=rotorShade(aircraftFrame(p-st.site.xyz,st),aircraftFrame(SUN,st),st);
    }
    let cosine=clamp(dot(n,view),0.,1.);
    let incident=reflect(-view,n);
    let reflection=reflectSky(incident);
    let glint=clamp(dot(incident,SUN),.0,1.);
    let fresnel=pow(1.-cosine,4.7);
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
    let dry=vec4(veil(outer+GOLD*highlight*flight.light.yzw,p),alpha);
    return glazing(dry,s,st,heli,aa);
}

// The other side of a portal, hung in its opening. A ray goes on from where it
// meets the sheet, in the space over there.
fn meadow(p:vec3<f32>,d:vec3<f32>)->vec3<f32>{
    let day=climate.field.w;
    let haze=climate.haze.rgb;
    let sun=climate.sun.xyz*vec3(1.,1.,-1.);
    let glow=max(dot(d,sun),0.);
    var c=mix(haze,vec3(.10,.27,.62)*day,smoothstep(.0,.55,d.y));
    let drift=d.xz/max(d.y+.12,.05)+climate.field.x*.01;
    c=mix(c,mix(haze,climate.solar.rgb*day,.6),smoothstep(.45,.7,fbm3(vec3(drift*1.3,3.),4))*smoothstep(.03,.3,d.y)*.8);
    c+=climate.solar.rgb*climate.solar.w*(pow(glow,40.)*.3+smoothstep(.9993,.9997,glow)*6.);
    // Three ranges of hills, each paler than the one before it.
    let way=atan2(d.z,d.x);
    for(var i=3;i>0;i--){
        let k=f32(i);
        let crest=(.02+.035*k)*(.4+1.2*fbm3(vec3(cos(way)*3.*k,sin(way)*3.*k,k*7.),4));
        c=mix(c,mix(vec3(.05,.13,.05)*day,haze,.25+.2*k),smoothstep(crest+.004,crest,d.y));
    }
    if d.y>=0. {return c;}
    let t=min(p.y/-d.y,90.);
    let at=p+d*t;
    let turf=fbm3(vec3(at.xz*.6,1.),3)*.7+.5*noise3(vec3(at.xz*vec2(17.,9.),2.));
    let path=smoothstep(1.5,.9,abs(at.x-u.custom[2].x)+noise3(vec3(at.xz,5.))*.6);
    let ground=mix(vec3(.075,.17,.028),vec3(.24,.19,.13),path)*(.35+turf);
    return mix(haze,ground*(climate.solar.rgb*climate.solar.w*.9+.45*day),exp(-t*.03));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    // Whoever has just come through stands beyond the sheet, in this world.
    let hero=climate.wonder.zw;
    if (u.camera.z-s.position.z)*(hero.y-s.position.z)<0. {discard;}
    let across=s.local_position.xy;
    let inside=u.custom[2].y-length(vec2(across.x,max(across.y-u.custom[2].z,0.)));
    if inside<0. {discard;}
    let ray=s.position-u.camera.xyz;
    let d=normalize(ray)*vec3(1.,1.,-1.);
    let at=s.local_position+u.custom[0].xyz;
    var c:vec3<f32>;
    if u.custom[0].w>.5 {
        c=meadow(vec3(at.x,max(at.y,.02),at.z),d);
    } else {
        c=temple(at*.1,d,.0,u.custom[1].xy,1.);
    }
    // A film stretched over the opening, thickest at the stone.
    let t=climate.field.x;
    let swirl=fbm3(vec3(across*1.7,t*.22),3)+.5*noise3(vec3(across*5.+swirl_at(across,t),t*.4));
    let edge=exp(-inside*5.5)+.35*exp(-inside*1.6)*smoothstep(.45,.8,swirl);
    return palette_output(vec4(c+u.custom[3].rgb*edge*(1.+.25*sin(t*1.7)),1.));
}
fn swirl_at(p:vec2<f32>,t:f32)->vec2<f32>{return vec2(sin(p.y*2.+t),cos(p.x*2.-t))*.4;}

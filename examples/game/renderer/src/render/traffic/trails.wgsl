// One control pair per tyre pulse. The camera moves in a floating
// origin, so the supplied centre is adjusted at room boundaries.
fn tyre_slot(index:f32)->u32 {return 2u*min(7u,u32(round(index)));}
fn deform(anchor:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    let i=tyre_slot(anchor.x);
    let origin=u.custom[i];
    let settings=u.custom[i+1u];
    let strength=settings.z;
    if strength<.001 {return vec3(0.);}
    let kind=u32(settings.w);
    let yaw=settings.x;
    let rear=vec3(-cos(yaw),0.,sin(yaw));
    let across=vec3(-rear.z,0.,rear.x);
    let side=select(-1.,1.,anchor.y>.5);
    let grain=fract(anchor.y*2.);
    let k=anchor.z;
    let jitter=fract(31.3*grain+6.751*k+dot(origin.xz,vec2(12.23,1.001)));
    let dir=6.283*jitter;
    let radial=vec3(cos(dir),0.,sin(dir));
    let age=max(0.,origin.w-.052*k);
    let up=vec3(0.,1.,0.);
    // These meshes are already in scene XZ, unlike room-local dust cards.
    let wind=vec3(climate.wind.x,0.,climate.wind.y);
    var drift=across*(side*settings.y);
    var size=.03;
    var stretch=1.;
    if kind==5u {
        // Pressurised jet. Droplets separate, fan out and fall.
        let speed=2.35+4.4*k;
        let t=age;
        drift=radial*(.048+t*(.13+1.19*grain))+up*max(.08,t*(speed-4.905*t));
        size=.017+.053*jitter;
        stretch=1.+.45*abs(speed-9.81*t);
    }else if kind==4u {
        drift+=radial*(.09+grain*.17);
        drift+=age*(up*(.69+k*.47)+rear*.42+radial*.12);
        size=(.057+.18*age)*(.67+.56*grain);
    }else if kind==6u {
        // The thin film on asphalt breaks up in a low, trailing fan.
        let t=min(age,.41);
        let rise=.46+strength*(.66+.97*k);
        // Stagger the release along the tyre path between successive pulses.
        let trail=grain*(.24+.78*strength);
        drift+=rear*(trail+t*(1.1+2.35*grain))+across*side*(.025+t*(.19+1.22*jitter));
        drift+=wind*(t*t*.23);
        drift.y=.024+max(0.,t*(rise-4.905*t));
        size=.014+.022*jitter+.093*t;
        stretch=1.+.27*max(0.,rise-9.81*t);
    }else if kind==3u {
        let speed=.89+strength*(1.+2.6*k);
        let t=min(age,speed/4.905);
        drift+=across*side*(.08+(.52+2.73*grain)*t);
        drift+=rear*t*(1.+1.8*jitter);
        drift.y=.027+(speed-4.905*t)*t;
        size=.014+.06*grain;
        stretch=1.+.54*abs(speed-9.81*t);
    }else if kind==1u && k>.60 {
        // Stones are much heavier than the fine trail.
        let speed=1.+strength*(.25+1.34*grain);
        let t=min(age,speed/4.905);
        drift+=(rear*(1.1+2.92*jitter)+radial*grain)*t;
        drift.y=.016+(speed-4.905*t)*t;
        size=.008+.025*jitter;
    }else{
        let spread=1.-exp(-3.1*age);
        drift+=radial*(.07+spread*.43*grain);
        drift.y=.059+spread*(.17+.31*k);
        drift+=rear*(.13+spread*(.13+.58*jitter));
        drift+=age*.075*wind;
        size=(.071+.36*spread)*(.61+.7*k);
    }
    let centre=origin.xyz+drift;
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let vertical=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    return centre+size*(uv.x*right+(2.*uv.y-1.)*stretch*vertical);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let i=tyre_slot(s.color.r);
    let info=u.custom[i+1u];
    let k=s.color.b;
    let kind=u32(info.w);
    let t=u.custom[i].w;
    let p=vec2(s.uv.x,2.*s.uv.y-1.);
    if t<.052*k || info.z<.001 {discard;}
    let day=clamp(climate.sun.w,0.,1.);
    let dusk=mix(vec3(.16,.204,.24),vec3(.88,.86,.819),day);
    let light=climate.solar.rgb*climate.solar.w;
    var c=mix(vec3(.611,.503,.376),vec3(.886,.787,.567),k);
    var alpha=.112*info.z;
    var duration=.83;
    var edge=dot(p,p);
    if kind==6u {
        duration=.23+.18*k;
        c=mix(vec3(.60,.639,.65),vec3(.91,.935,.95),k);
        alpha=(.13+.12*k)*info.z;
    }else if kind==3u || kind==5u {
        duration=select(.54,.95,kind==5u);
        let core=1.-smoothstep(.03,.73,edge);
        let glint=pow(max(0.,1.-length(p-vec2(-.23,.21))),4.);
        c=vec3(.71,.866,.941)+light*glint*.54;
        alpha=(.18+.35*glint+.16*core)*info.z;
    }else if kind==1u && k>.60 {
        duration=.45;
        alpha=.92;
        edge=abs(p.x)*.68+abs(p.y)*.96;
        c=mix(vec3(.19,.127,.066),vec3(.49,.347,.224),s.color.g);
    }else{
        if kind==4u || kind==2u {
            c=mix(vec3(.47,.51,.54),vec3(.86,.89,.92),k);
            alpha*=select(.67,.48,kind==4u);
            duration=.94;
        }
        edge+=.139*sin(p.x*8.+k*7.8)*cos(p.y*9.+5.*t);
    }
    let visibility=smoothstep(.26,.95,length(s.view_position))*(1.-smoothstep(23.,32.,length(s.view_position)));
    let a=alpha*visibility*(1.-smoothstep(.09,1.,edge))*(1.-smoothstep(duration*.23,duration,t));
    if a<.001 {discard;}
    return palette_output(vec4(c*(dusk+light*.19),a));
}

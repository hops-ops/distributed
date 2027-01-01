fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return crest_pos(crests[vertex_instance_index],uv);
}
// Which way the sheet faces, from the curve that `crest_pos` bends it along. The triangles
// are too large for it.
fn crest_normal(w:Crest,along:f32,v:f32,cycle:f32)->vec3<f32>{
    let seed=SEA_TAU*w.life.y;
    let curl=w.stage.y*crest_end(along)*mix(.56,1.,smoothstep(.18,.58,cycle));
    let rise=profile(v+.02,curl)-profile(v-.02,curl);
    let bend=.518*cos(along*3.7+seed)+.483*cos(along*10.5+seed+cycle*3.8);
    let lean=w.water.z*w.water.w+bend*w.center.w;
    let up_face=vec3(w.shore.x*rise.x*w.center.w,rise.y*w.shore.w,w.shore.y*rise.x*w.center.w);
    let beside=vec3(-w.shore.y*w.shore.z+w.shore.x*lean,0.,w.shore.x*w.shore.z+w.shore.y*lean);
    return normalize(cross(beside,up_face)+vec3(0.,1.e-5,0.));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let w=crests[s.instance_index];
    let across=s.uv.x*2.-1.;
    let v=s.uv.y;
    let cycle=peel(w,across);
    let eye=normalize(u.camera.xyz-s.position);
    let away=length(s.view_position);
    let detail=1.-smoothstep(9.,34.,away);
    let elevation=max(0.,profile(v,w.stage.y).y)*crest_end(across);
    // Bubbles are as large on short and long crests: along it and up the sheet in metres.
    let seed=w.life.y*29.;
    let q=vec2(across*w.shore.z,v*2.6*w.center.w-cycle*1.3)+seed;
    let thread=surf_noise(q*vec2(2.9,1.8));
    let eddy=surf_noise(q*5.2+thread*2.);
    let froth=surf_noise(q*14.+vec2(thread,eddy)*3.);
    let pores=mix(.5,surf_noise(q*52.+froth*3.),detail);
    // The small waves of the sea run over it, and stretch where it stands up.
    let off=s.position.xz-w.center.xz;
    let p=w.water.xy+vec2(off.x,-off.y);
    let slope=sea_band(p,0u).shading.xy+sea_band(p,1u).shading.xy
        +(sea_band(p,2u).shading.xy+.75*sea_band(p,3u).shading.xy
        +.34*(vec2(surf_noise(q*vec2(9.,4.)),surf_noise(q*vec2(11.,5.)+31.))-.5)
        +.22*(vec2(surf_noise(q*vec2(31.,17.)),surf_noise(q*vec2(29.,15.)+17.))-.5))*detail;
    var normal=crest_normal(w,across,v,cycle);
    normal*=select(-1.,1.,dot(normal,eye)>=0.);
    let tilt=vec3(-slope.x,0.,slope.y);
    normal=normalize(normal+tilt+vec3(0.,.8*(slope.x+slope.y)*(1.-abs(normal.y)),0.));
    let sun=normalize(climate.sun.xyz);
    let light=mix(.13,.92,climate.field.w)*(1.-.26*climate.air.x);
    let fresnel=.0204+.9796*pow(1.-clamp(dot(eye,normal),0.,1.),5.);
    let reflected=reflect(-eye,normal);
    // Light comes through the thin lip, and hardly through the foot.
    let thin=smoothstep(.45,.98,elevation)*w.stage.y*(.25+.75*climate.solar.w);
    let back=pow(max(0.,dot(-eye,sun)*.5+.5),3.)*thin;
    // Below is the same water as around it, and as deep.
    let screen=s.clip.xy/vec2<f32>(textureDimensions(viewport_color));
    let bent=screen+vec2(normal.x,-normal.z)*.02*smoothstep(0.,.2,elevation);
    var gap=viewport_read_depth(bent)+s.view_position.z;
    let at=select(screen,bent,gap>0.);
    // On the outline of a thing before the wave even its own pixel can be nearer.
    if gap<=0. {gap=max(0.,viewport_read_depth(screen)+s.view_position.z);}
    let through=exp(-gap*away/max(.1,-s.view_position.z)*vec3(3.48,1.49,1.08));
    let scatter=palette_radiance(mix(vec3(.0125,.2675,.392),vec3(.021,.46,.50),.7*thin));
    let cavity=1.-.45*w.stage.y*smoothstep(.56,.695,v)*(1.-smoothstep(.73,.84,v));
    let body=(viewport_read_color(at)*through+scatter*(1.-through)*light*(1.+.5*back))*cavity;
    let sky=palette_radiance(mix(climate.haze.rgb,vec3(.30,.54,.82)*light,smoothstep(-.10,.65,reflected.y)));
    let mirrored=mix(scatter*light,sky,smoothstep(-.25,.05,reflected.y));
    let nh=max(0.,dot(normal,normalize(eye+sun)));
    let rough=.075+.11*(1.-detail);
    let lobe=rough*rough/(3.14159*pow(max(1.e-4,nh*nh*(rough*rough-1.)+1.),2.));
    let glint=clamp(lobe*fresnel*max(0.,dot(normal,sun)),0.,1.1)*climate.solar.w;
    let glass=mix(body,mirrored,.085+.915*fresnel)+climate.solar.rgb*glint;
    // The lip breaks into foam, that tumbles down the face and boils at its foot.
    let bubbles=1.-abs(2.*surf_noise(q*27.+froth*4.)-1.);
    let texture=thread*.20+eddy*.22+froth*.24+pores*.18+bubbles*.16;
    let roll=clamp((cycle-.31)/.5,0.,1.);
    let offset=(thread-.5)*.22+(eddy-.5)*.14;
    let lip=1.-smoothstep(.02,.10+.16*roll,abs(v-.42-roll*.13-offset));
    let churn=smoothstep(.50,.80,cycle)*smoothstep(.50,.66,v+offset*.6)*(1.-smoothstep(.80,.97,v+offset));
    // It leaves streaks on the back, and draws out those of the wave before.
    let drawn=vec2(across*w.shore.z*5.+1.6*thread,v*3.4-cycle*2.)+seed;
    let streaks=surf_noise(drawn)*.6+surf_noise(drawn*vec2(2.7,3.1))*.4;
    let trail=.52*smoothstep(.35,.70,streaks)*smoothstep(.08,.30,v)*(1.-smoothstep(.45,.62,v))*(.35+.65*w.stage.z);
    let air=max(w.stage.z*max(lip*.95,churn*.9),trail)*crest_end(across*.85);
    let foam=smoothstep(.93-air*.90,1.05-air*.80,texture+.10)*smoothstep(.0,.12,air);
    let white=mix(vec3(.72,.84,.85),vec3(.93,.98,.97),smoothstep(.25,.75,froth*.3+pores*.4+bubbles*.3))*mix(.20,1.,climate.field.w);
    let color=mix(glass,palette_radiance(white),foam*.95)+vec3(.3,.47,.57)*climate.optics.x;
    // The rim of the lip is torn.
    let torn=smoothstep(.0,.05,abs(v-.60)-.055*smoothstep(.50,.72,texture+.1*roll)*w.stage.y);
    // What is behind it is in its color already.
    let raised=smoothstep(.015,.16,elevation)*smoothstep(.045,.22,w.shore.w);
    let edge=smoothstep(.01,.24,v)*(1.-smoothstep(.74,.98,v+offset*.3))*(1.-smoothstep(.80,.99,abs(across)));
    let alpha=edge*w.life.x*max(raised,foam*.95)*mix(1.,torn,.8);
    return thinned_linear(vec4(color,alpha*smoothstep(w.center.y-.05,w.center.y+.04,u.camera.y)),s);
}

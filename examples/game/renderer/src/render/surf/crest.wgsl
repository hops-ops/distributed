fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return crest_pos(crests[vertex_instance_index],uv);
}
fn viewport_read_color(at:vec2<f32>)->vec3<f32>{
    let size=vec2<i32>(textureDimensions(viewport_color));
    let q=clamp(vec2<i32>(at*vec2<f32>(size)),vec2(0),size-1);
    return textureLoad(viewport_color,q,0).rgb;
}
// Which way the sheet faces, from the curve that `crest_pos` bends it along. The triangles
// are too large for it.
fn crest_normal(w:Crest,along:f32,v:f32,cycle:f32)->vec3<f32>{
    let seed=SEA_TAU*w.life.y;
    let curl=w.stage.y*(1.-smoothstep(.68,1.,abs(along)))*mix(.56,1.,smoothstep(.18,.58,cycle));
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
    let edge=(1.-smoothstep(.66,.99,abs(across)))*smoothstep(.01,.24,v)*(1.-smoothstep(.74,.98,v));
    let eye=normalize(u.camera.xyz-s.position);
    let seed=w.life.y*29.;
    // Advected ribbons of air break into finer and less coherent bubbles
    // at the foot. Keep their density in metres on short and long crests.
    let q=vec2(across*w.shore.z*2.2,v*5.8-cycle*2.9)+seed;
    let thread=surf_noise(q*vec2(1.3,.68));
    let eddy=surf_noise(q*2.35+thread*2.);
    let froth=surf_noise(q*6.1+vec2(thread,eddy)*2.);
    let pores=surf_noise(q*16.+froth*2.);
    let tilt=vec3(eddy-.5,0.,froth-.5);
    var normal=crest_normal(w,across,v,cycle);
    normal=normalize(normal*select(-1.,1.,dot(normal,eye)>=0.)+tilt*.19);
    let sun=normalize(climate.sun.xyz);
    let fresnel=.0204+.9796*pow(1.-clamp(abs(dot(eye,normal)),0.,1.),5.);
    let reflected=reflect(-eye,normal);
    let light=.17+.83*climate.sun.w;
    let lobe=pow(max(0.,dot(normal,normalize(eye+sun))),86.)*light;
    let back=pow(max(0.,dot(-normal,sun)),1.4)*(.25+.75*w.stage.y);
    let elevation=max(0.,profile(v,w.stage.y).y);
    // Light comes through the thin lip, and hardly through the foot.
    let thin=smoothstep(.45,.98,elevation);
    let face=mix(vec3(.012,.115,.175),vec3(.045,.30,.30),thin);
    let screen=s.clip.xy/vec2<f32>(textureDimensions(viewport_color));
    let transmitted=viewport_read_color(screen+vec2(normal.x,-normal.y)*.007*elevation);
    let cavity=1.-.30*w.stage.y*smoothstep(.56,.695,v)*(1.-smoothstep(.73,.84,v));
    let body=mix(transmitted,face*light,smoothstep(.02,.45,elevation)*mix(.80,.62,thin)*(1.-.7*smoothstep(.62,.80,v)))*cavity;
    let sky=mix(climate.haze.rgb,vec3(.30,.54,.82)*light,smoothstep(-.10,.65,reflected.y));
    let glass=mix(body+vec3(.048,.25,.23)*back*light*elevation,sky,fresnel*.68)+climate.solar.rgb*lobe*.72;
    let roll=clamp((cycle-.31)/.5,0.,1.);
    let offset=(thread-.5)*.17+(eddy-.5)*.12+(froth-.5)*.082;
    let membrane=abs(v-.37-roll*.153-offset);
    let ribbon=1.-smoothstep(.006,.044+roll*.092,membrane);
    let churn=smoothstep(.54,.86,cycle)*(1.-smoothstep(.04,.21,abs(v-.78+offset)));
    let stream=(1.-smoothstep(.03,.28,membrane))*smoothstep(.47,.76,eddy+.24*(froth-.5));
    let air=w.stage.z*(ribbon*.78+stream*.5+churn*.85);
    let lace=smoothstep(.28,.74,thread*.26+eddy*.22+froth*.3+pores*.22+.07*air);
    // The face climbs through foam of the wave before and draws it out into streaks.
    let drawn=vec2(across*w.shore.z*11.+1.6*thread+.8*eddy,v*4.2-cycle*2.)+seed;
    let veins=smoothstep(.52,.86,surf_noise(drawn)*.55+surf_noise(drawn*vec2(2.7,3.1))*.30+pores*.22)*
        smoothstep(.30,.62,surf_noise(q*vec2(.8,.5)+7.))*smoothstep(.10,.26,v)*(1.-smoothstep(.40,.55,v));
    let foam=clamp(air*(.22+lace)+.62*veins*smoothstep(.10,.40,elevation),0.,.96);
    let white=mix(vec3(.56,.83,.81),vec3(.97,1.,1.),.25+.75*pores)*(.15+.85*light);
    let color=mix(glass,white,foam)+vec3(.3,.47,.57)*climate.optics.x;
    // What is behind it is in its color already.
    let raised=smoothstep(.02,.22,elevation)*smoothstep(.045,.22,w.shore.w);
    let alpha=edge*w.life.x*max(raised,foam*.95);
    return thinned(vec4(color,alpha*smoothstep(w.center.y-.05,w.center.y+.04,u.camera.y)),s);
}

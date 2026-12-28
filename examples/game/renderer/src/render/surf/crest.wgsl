fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return crest_pos(crests[vertex_instance_index],uv);
}
fn viewport_read_color(at:vec2<f32>)->vec3<f32>{
    let size=vec2<i32>(textureDimensions(viewport_color));
    let q=clamp(vec2<i32>(at*vec2<f32>(size)),vec2(0),size-1);
    return textureLoad(viewport_color,q,0).rgb;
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
    var normal=normalize(cross(dpdx(s.position),dpdy(s.position)));
    normal=normalize(normal*select(-1.,1.,dot(normal,eye)>=0.)+tilt*.19);
    let sun=normalize(climate.sun.xyz);
    let fresnel=.0204+.9796*pow(1.-clamp(abs(dot(eye,normal)),0.,1.),5.);
    let reflected=reflect(-eye,normal);
    let light=.17+.83*climate.sun.w;
    let lobe=pow(max(0.,dot(normal,normalize(eye+sun))),86.)*light;
    let back=pow(max(0.,dot(-normal,sun)),1.4)*(.25+.75*w.stage.y);
    let elevation=max(0.,profile(v,w.stage.y).y);
    let face=mix(vec3(.013,.115,.21),vec3(.025,.38,.425),smoothstep(.15,.92,elevation));
    let screen=s.clip.xy/vec2<f32>(textureDimensions(viewport_color));
    let transmitted=viewport_read_color(screen+vec2(normal.x,-normal.y)*.007*elevation);
    let cavity=1.-.44*w.stage.y*smoothstep(.56,.695,v)*(1.-smoothstep(.73,.84,v));
    let body=mix(transmitted,face*light,.21+.28*elevation)*cavity;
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
    let foam=clamp(air*(.22+lace),0.,.96);
    let white=mix(vec3(.56,.83,.81),vec3(.97,1.,1.),.25+.75*pores)*(.15+.85*light);
    let color=mix(glass,white,foam)+vec3(.3,.47,.57)*climate.optics.x;
    let raised=smoothstep(.055,.54,elevation)*smoothstep(.045,.22,w.shore.w);
    let alpha=edge*w.life.x*clamp(max(raised*(.54+.37*fresnel),foam*.95),0.,.96);
    return aired(vec4(color,alpha*smoothstep(w.center.y-.05,w.center.y+.04,u.camera.y)),s);
}

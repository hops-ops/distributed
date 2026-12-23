fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return crest_pos(crests[vertex_instance_index],uv);
}
// The retained water draw supplies transmitted color beneath the crest.
// This keeps the curved sheet integrated with its actual wave field.
fn viewport_read_color(at:vec2<f32>)->vec3<f32>{
    let size=vec2<i32>(textureDimensions(viewport_color));
    let q=clamp(vec2<i32>(at*vec2<f32>(size)),vec2(0),size-1);
    return textureLoad(viewport_color,q,0).rgb;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let w=crests[s.instance_index];
    let across=s.uv.x*2.-1.;
    let v=s.uv.y;
    let edge=(1.-smoothstep(.62,.99,abs(across)))*smoothstep(.012,.12,v)*(1.-smoothstep(.87,.995,v));
    let eye=normalize(u.camera.xyz-s.position);
    var normal=normalize(cross(dpdx(s.position),dpdy(s.position)));
    normal*=select(-1.,1.,dot(normal,eye)>=0.);
    let sun=normalize(climate.sun.xyz);
    let fresnel=.0204+.9796*pow(1.-max(.0,abs(dot(eye,normal))),5.);
    let reflected=reflect(-eye,normal);
    let light=.24+.76*climate.sun.w;
    let lobe=pow(max(0.,dot(normal,normalize(eye+sun))),86.)*light;
    let back=pow(max(0.,dot(-normal,sun)),1.4)*(.25+.75*w.stage.y);
    let elevation=max(0.,profile(v,w.stage.y).y);
    let face=mix(vec3(.025,.18,.31),vec3(.045,.32,.40),smoothstep(.28,.78,v));
    let screen=s.clip.xy/vec2<f32>(textureDimensions(viewport_color));
    let transmitted=viewport_read_color(screen+vec2(normal.x,-normal.y)*.005*elevation);
    let body=mix(transmitted,face*(.61+.39*light),.18+.24*elevation);
    let sky=mix(climate.haze.rgb,vec3(.40,.64,.82),smoothstep(-.10,.65,reflected.y));
    let glass=mix(body+vec3(.035,.13,.16)*back*light*elevation,sky,fresnel*.48)+climate.solar.rgb*lobe*.62;
    let q=vec2(s.uv.x*17.,v*11.-w.stage.w*6.)+w.life.y*7.;
    let foam_noise=.6*surf_noise(q*2.7)+.4*surf_noise(q*8.3);
    let lip=smoothstep(.36,.52,v)*(1.-smoothstep(.65,.94,v));
    let lace=smoothstep(.35,.70,foam_noise+lip*w.stage.y*.20);
    let foam=clamp((lip*w.stage.z*1.38+.38*w.stage.z*smoothstep(.65,.94,v))*lace,0.,1.);
    let white=mix(vec3(.54,.78,.76),vec3(.93,.99,.99),light)*(.84+.16*foam_noise);
    let color=mix(glass,white,foam)+vec3(.3,.47,.57)*climate.optics.x;
    let raised=smoothstep(.08,.42,elevation)*smoothstep(.025,.14,w.shore.w);
    let alpha=edge*w.life.x*clamp(max(raised*(.27+.45*fresnel),foam*.91),0.,.98);
    return vec4(color,alpha*smoothstep(w.center.y-.05,w.center.y+.04,u.camera.y));
}

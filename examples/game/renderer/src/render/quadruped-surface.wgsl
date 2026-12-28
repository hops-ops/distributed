fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    m.shadow_position=vec3(1.e6);
    let part=i32(round(s.uv.x));
    let info=u.custom[0];
    let color=pigment;
    let v=normalize(-s.view_position);
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let g=cross(dy,dx);
    if dot(g,g)>1.e-18 {
        let mapped=normalize(select(-g,g,dot(v,g)>0.));
        // Keep the softness of the original vertex normals while following
        // the turned skull and flexing legs under an oblique sun.
        let weight=select(.26,.63,part>1);
        m.normal=normalize(mix(m.normal,mapped,weight));
    }
    let a=cross(dy,m.normal);
    let b=cross(m.normal,dx);
    let area=dot(dx,a);
    let drift=dpdx(fibre_height)*a+dpdy(fibre_height)*b;
    let normal=m.normal;
    m.normal=normalize(normal-drift*sign(area)/max(1.e-11,abs(area)));
    let edge=pow(1.-clamp(dot(normal,v),0.,1.),3.);
    let eye=part==4 || part==20;
    let metal=part==9 || part==19;
    let coat=has_coat(part);
    let sheen=select(select(.80,.49,part==18),.35,metal);
    let hoof=info.x==5. && part>=14 && part<=17;
    m.roughness=select(select(sheen,.42,hoof),.17,eye || part==5);
    m.metalness=select(0.,.72,metal);
    m.emissive=color*select(.017,.22,eye);
    if coat {
        m.roughness=clamp(.76-fur*.23,.54,.94);
        let world=(transpose(u.view)*vec4(normal,0.)).xyz;
        let lift=smoothstep(-.61,.74,world.y);
        m.emissive+=edge*(vec3(.018,.014,.009)+color*.18)*(.43+.57*lift);
        m.thickness_color=vec3(.19,.102,.051)*sqrt(color);
        m.thickness=vec4(.27,.011,.64,3.2);
        m.thickness_scale=select(.72,2.,part==3);
    }
    if part==4 || part==5 || metal {
        let ray=(transpose(u.view)*vec4(reflect(-v,m.normal),0.)).xyz;
        let sky=smoothstep(.03,.52,ray.y)*(.041+edge*.211);
        m.emissive+=vec3(.57,.76,1.)*sky*select(1.,.35,part==5);
        for(var i=0u;i<light_count();i++) {
            if light_type(i)==0. && any(u.light_color[i].rgb>vec3(0.)) {
                let d=max(0.,dot(ray,u.light_position[i].xyz));
                m.emissive+=u.light_color[i].rgb*(.3*pow(d,87.)+.035*pow(d,14.));
            }
        }
    }
    if part==20 {m.emissive+=vec3(.96,.91,.85);}
    let energy=select(select(vec3(.06,.54,1.),vec3(1.,.29,.032),info.x==4.),vec3(.82,.92,.17),info.x==5.);
    let strength=max(info.w,u.custom[3].w*.66);
    if part==19 {m.emissive+=energy*(.41+strength);}
    if part==9 && info.y>=2. {m.emissive+=vec3(.62,.31,.072)*(.45+.013*min(floor(info.y),13.));}
    if part==8 || part==18 {m.emissive+=energy*(strength*.93);}
    m.emissive+=energy*edge*strength*.75;
    return without_sky(s,m,.48);
}

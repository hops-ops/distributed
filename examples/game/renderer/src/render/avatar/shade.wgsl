// Physical dyes affect diffuse light. The environmental reflection, eye
// moisture and hair highlights must retain the color of the light.
fn vesper_sq(x:f32)->f32 { return x*x; }
fn vesper_gauss(p:vec2<f32>,center:vec2<f32>,radius:vec2<f32>)->f32 {
    let d=(p-center)/radius;
    return exp(-dot(d,d));
}
fn vesper_luma(c:vec3<f32>)->f32 {
    return dot(c,vec3(.2126,.7152,.0722));
}

fn vesper_hash(p:vec2<f32>)->f32 {
    var a=fract(vec3(p.xyx)*vec3(.1031,.103,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn vesper_noise(p:vec2<f32>)->f32 {
    let a=floor(p);
    let b=smoothstep(vec2(0.),vec2(1.),fract(p));
    return mix(mix(vesper_hash(a),vesper_hash(a+vec2(1.,0.)),b.x),
        mix(vesper_hash(a+vec2(0.,1.)),vesper_hash(a+vec2(1.)),b.x),b.y);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let kind=u.custom[7].x;
    let pigment=u.custom[6];
    var color=base.rgb;
    if kind==1. {
        let uv=s.uv1*vec2(180.,240.);
        let strand=vesper_noise(vec2(abs(uv.x-90.)+.25*uv.y,uv.y*.38)*1.6);
        let grain=vesper_noise(s.uv*490.);
        let breakup=(strand-.5)*3.4+(grain-.5)*4.;
        let cover=smoothstep(-5.6,4.1,s.uv2.x+breakup);
        let dye=srgb_input(pigment.rgb);
        let follicle=mix(.88,.993,strand)*mix(.84,1.,grain);
        if pigment.w==6. {
            color=mix(color,dye*(.33+.81*strand),cover*follicle);
        }
        let style=u.custom[8].w;
        let line=s.uv2.y+breakup*1.18;
        var scalp=smoothstep(-6.,11.,line)*.73;
        if style==3. {
            scalp=.18*smoothstep(-5.,27.,line);
        } else if style==5. {
            let x=abs(uv.x-90.);
            let undercut=(1.-smoothstep(13.,30.,x+breakup))*smoothstep(-1.,10.,line);
            scalp=.34*smoothstep(-2.,24.,line)+.66*undercut;
        }
        let down=vesper_noise(s.uv*1160.);
        color=mix(color,dye*.47,scalp*mix(.62,1.,down));
    } else if kind==2. {
        let radius=length(s.uv-vec2(.5));
        let iris=smoothstep(.06,.08,radius)*(1.-smoothstep(.178,.207,radius));
        color*=mix(vec3(.84),pow(pigment.rgb,vec3(2.1))*.61,iris);
    } else if pigment.w==2. || pigment.w==5. {
        let value=vesper_luma(color);
        let scale=select(49.,22.,kind==7. || kind==6.);
        let shade=clamp(value*scale,.11,2.6);
        let tint=srgb_input(pigment.rgb);
        color=tint*shade*select(1.,.73,pigment.w==5.);
        if kind==7. || pigment.w==5. {
            let edge=smoothstep(.12,.78,s.color.r);
            color=mix(tint*clamp(shade,.25,.78),srgb_input(u.custom[8].rgb)*.67,edge);
        }
    } else if pigment.w!=4. {
        let dye=select(pigment.rgb,mix(vec3(1.),pigment.rgb,.74),pigment.w==3.);
        color*=pow(dye,vec3(2.1));
    }
    if kind>=8. && kind<=14. {
        vesper_weave=vesper_cloth(s,kind);
        color*=vesper_weave.albedo;
    }
    vesper_film=vesper_exposure(s,color,kind);
    return vec4(vesper_film.color,base.a);
}

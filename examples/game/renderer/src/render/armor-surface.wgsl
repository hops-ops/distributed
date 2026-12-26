fn transform_surface(s:VertexOut,m:LitSurface)->LitSurface{
    var out=m;
    let n=m.normal;
    let eye=normalize(-s.view_position);
    let rim=pow(1.-clamp(dot(n,eye),0.,1.),3.);
    let finish=i32(round(s.uv.y));
    let armor=finish==1;
    let gold=finish==2;
    let polished=finish==3 || finish==4;
    let edge=finish==4;
    let fuller=finish==5;
    let gem=finish==6;
    let signal=finish==7;
    let charge=u.custom[1].w;
    let flash=u.custom[3].x;
    let key=mix(vec3(.72,.85,1.),climate.solar.rgb,climate.sun.w);
    let reflected_view=reflect(-eye,n);
    let reflected_world=normalize((transpose(u.view)*vec4(reflected_view,0.)).xyz);
    let horizon=pow(1.-abs(reflected_world.y),5.);
    let top=smoothstep(-.16,.80,reflected_world.y);
    let sky=mix(climate.haze.rgb,vec3(.39,.59,.88),.58);
    let ground=vec3(.081,.110,.107);
    let environment=mix(ground,sky,top)*(0.20+0.80*climate.sun.w);
    let sun_glint=pow(max(0.,dot(reflected_world,climate.sun.xyz)),28.);
    let broad_spec=pow(max(0.,dot(reflected_world,climate.sun.xyz)),5.);
    let gleam=key*(.24*horizon+.16*broad_spec+.62*sun_glint)*(.25+.75*climate.sun.w);
    // Wet finishes sharpen existing specular lobes; the bevel and fuller
    // retain contrasting optical materials throughout the swing.
    let wet=clamp(climate.haze.w+.25*step(.01,u.custom[2].w),0.,1.);
    out.roughness=.76*(1.-.35*wet);
    out.metalness=.08;
    out.emissive=s.color.rgb*(.055+.11*climate.moon.w)+key*rim*.051;
    if armor {
        out.roughness=.42*(1.-.46*wet);
        out.metalness=.31;
        out.emissive+=environment*.10+key*rim*.10+s.color.rgb*.055;
    }
    if gold {
        out.roughness=.34*(1.-.38*wet);
        out.metalness=.55;
        out.emissive+=s.color.rgb*(.13+rim*.21)+environment*vec3(.32,.17,.06)+gleam*vec3(.38,.24,.095);
    }
    if polished {
        out.roughness=select(.32,.20,edge)*(1.-.30*wet);
        out.metalness=.56;
        let reflection=environment*select(.41,.64,edge)+gleam*select(.58,1.02,edge);
        out.emissive+=reflection+s.color.rgb*select(.12,.24,edge)+key*rim*.12;
    }
    if fuller {
        out.roughness=.43;
        out.metalness=.30;
        out.emissive+=environment*vec3(.08,.16,.24)+s.color.rgb*.14;
    }
    if gem {
        out.roughness=.18;
        out.metalness=.14;
        out.emissive+=s.color.rgb*(.28+.17*rim)+gleam*.38;
    }
    if signal {
        out.roughness=.46;
        out.metalness=.0;
        let pulse=.88+.12*sin(u.custom[0].x*2.8+u.custom[2].z);
        out.emissive+=s.color.rgb*(1.05+.38*rim+.55*charge)*pulse;
    }
    out.emissive+=vec3(1.,.36,.15)*(.7*flash+charge*charge*.29);
    return without_sky(s,out,.42);
}

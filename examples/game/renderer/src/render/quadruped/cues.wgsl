// The same three strips make a protective band, a fan of rake marks
// or two dusty crests and a smaller rim at the point of impact.
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{
    let info=u.custom[0];
    let lane=floor(uv.y*.5);
    let v=uv.y-2.*lane;
    let t=uv.x;
    let f=clamp(info.y,0.,1.);
    let arc=t*6.2831853;
    if info.x==4. {
        let phase=arc+.24*info.z+lane*2.0944;
        let spin=vec2(cos(phase),sin(phase));
        let rise=smoothstep(0.,.51,f);
        let r=.57+.102*rise+.08*sin(3.14159*v)+lane*.012;
        let h=.037+(.14+.33*rise)*v+.064*lane+.058*sin(phase*2.+1.53*lane);
        return vec3(spin.x*r,h,spin.y*r);
    }
    if info.x==6. {
        let reach=select(1.28,2.,info.w>=2.);
        let ripple=.057*sin(arc*8.+lane)+.031*sin(arc*13.+1.);
        let r=.12+(reach-.12)*(1.-(1.-f)*(1.-f))*(1.-.146*lane)
              +ripple+v*.12;
        let h=.035+.18*v*lane+.11*sin(3.14159*f)+.53*ripple;
        return vec3(cos(arc)*r,h,sin(arc)*r);
    }
    let kick=select(.68,1.,info.x==5.);
    let hand=select(1.,-1.,lane==1. && info.x==1.);
    let spread=kick*(t-.5)*.69;
    let bend=sin(t*3.14159);
    let y=u.custom[1].x*.68+.15+(.5-t)*kick*.62+.093*lane-.23*f;
    return vec3(.29*bend+.22*f-.09,y+v*kick*.085*bend,hand*spread+.074*(lane-1.));
}

fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let info=u.custom[0];
    let lane=floor(s.uv.y*.5);
    let v=clamp(s.uv.y-2.*lane,0.,1.);
    let t=s.uv.x;
    let f=clamp(info.y,0.,1.);
    let rim=1.-smoothstep(.012,.095,min(v,1.-v));
    if info.x==4. {
        let segment=abs(fract(t*3.+.5)-.5);
        let cut=1.-smoothstep(.248,.375,segment);
        let bead=.5+.5*cos(18.84956*t+.28*info.z);
        let band=1.-smoothstep(.009,.043,abs(v-.166));
        let glow=exp(-6.*v)+.75*rim+.22*band;
        let c=mix(vec3(.071,.56,1.),vec3(.79,.98,1.),.72*rim);
        return vec4(c,cut*min(.8,(.09+.48*glow)*(.42+.58*bead)*(.9-.22*lane)));
    }
    let fade=1.-smoothstep(.29,1.,f);
    if info.x==6. {
        let dust=.61+.24*sin(62.83185*t+4.7*lane)+.15*cos(169.65*t);
        let glow=exp(-v*5.2);
        let color=mix(vec3(.8,.52,.18),vec3(1.,.98,.69),glow+.08*lane);
        return vec4(color,dust*fade*(.41*glow+.44*(1.-v))*(1.-.21*lane));
    }
    let cut=1.-smoothstep(.36,.49,abs(t-.5));
    let core=1.-smoothstep(.025,.41,abs(v-.61));
    let light=mix(vec3(1.,.37,.11),vec3(1.,.98,.88),core);
    return vec4(light,fade*cut*(.64*core+.32*(1.-rim)));
}

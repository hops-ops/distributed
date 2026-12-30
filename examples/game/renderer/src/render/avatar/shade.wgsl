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

// Band-limit the strand variation in screen space. Individual strands
// coalesce into locks as the camera pulls back or the head turns.
var<private> vesper_strands:f32;
var<private> vesper_coverage:f32;
fn vesper_fibers(uv:vec2<f32>)->f32 {
    let u=uv.x;
    let t=uv.y;
    let bend=.008*sin(6.1*t+u*21.)+.0036*sin(t*13.3+u*24.)+.002*sin(t*18.1-u*15.);
    let pitch=fwidth(u);
    let a=vesper_noise(vec2((u+bend)*31.,2.7*t))-.5;
    let b=vesper_noise(vec2((u+.81*bend)*101.,1.9*t))-.5;
    let c=vesper_noise(vec2((u+1.23*bend)*247.,3.2*t))-.5;
    return .76*a*(1.-smoothstep(.023,.055,pitch))
          +1.18*b*(1.-smoothstep(.006,.021,pitch))
          +.83*c*(1.-smoothstep(.0028,.009,pitch));
}

// How much of the skin the hair that grows on it hides. A photographed face has it as a
// layer (vesper/footage): red are brows and stubble, green is the beard, blue how light a
// hair is. The head has the first half of the atlas across and the second half down.
var<private> vesper_growth:f32;

// The light that comes out of a place of skin but fell nearby (scatter.rs).
var<private> vesper_glow:vec3<f32>;

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let kind=u.custom[7].x;
    // The opaque path resets alpha after its discard test. Preserve the
    // filtered mask for multisample coverage in the output hook.
    vesper_coverage=base.a;
    let pigment=u.custom[6];
    var color=base.rgb;
    // Only a photographed skin fills the emissive slot (vesper/attach.mjs).
    // Its linear .5 is the chosen tone. It replaces the paint skipped below.
    let photo=EMISSIVE_MAP && (kind==1. || kind==3.);
    if photo {color*=2.;}
    if kind==1. {
        let uv=s.uv1*vec2(180.,240.);
        let strand=vesper_noise(vec2(abs(uv.x-90.)+.25*uv.y,uv.y*.38)*1.6);
        let grain=vesper_noise(s.uv*490.);
        let breakup=(strand-.5)*3.4+(grain-.5)*4.;
        let cover=smoothstep(-5.6,4.1,s.uv2.x+breakup);
        let dye=srgb_input(pigment.rgb);
        let follicle=mix(.88,.993,strand)*mix(.84,1.,grain);
        let mm=vec2(abs(uv.x-90.),uv.y+1470.);
        if photo {
            let grown=textureSample(emissive_map,emissive_sampler,vec2(2.*s.uv.x,2.*s.uv.y-1.)).rgb;
            // Dark hair was photographed. Light hair shows as little where it is thin.
            let pale=dot(dye,vec3(.2126,.7152,.0722));
            vesper_growth=pow(max(grown.r,grown.g*f32(pigment.w==6.)),1.+2.*pale);
            color=mix(color,2.6*grown.b*dye,vesper_growth);
        }
        if pigment.w==6. && !photo {
            // A directional shadow just underneath the short 3D bristles.
            // The moustache sweeps outward. Jaw hairs point down the chin.
            let upper=vesper_gauss(mm,vec2(13.,1546.),vec2(16.,7.4));
            let under=vesper_gauss(mm,vec2(7.,1518.),vec2(13.,9.));
            let stroked=vesper_noise(vec2((mm.x+.96*upper*(mm.y-1544.))*.98,mm.y*.23));
            let lip=vesper_gauss(mm,vec2(3.,1533.),vec2(18.,6.4));
            let growth=max(cover,clamp(1.09*upper+.77*under,0.,1.))*(1.-.85*lip);
            let density=smoothstep(-1.6,6.,s.uv2.x+breakup);
            color=mix(color,dye*(.24+.61*stroked+.36*strand),growth*max(follicle,density*.94));
            color*=1.-.18*upper-.12*under;
        }
        let style=u.custom[8].w;
        let line=s.uv2.y+breakup*1.18;
        var scalp=smoothstep(-6.,11.,line)*.73;
        if style==3. {
            scalp=select(.18,0.,photo)*smoothstep(-5.,27.,line);
        } else if style==5. {
            let x=abs(uv.x-90.);
            let undercut=(1.-smoothstep(13.,30.,x+breakup))*smoothstep(-1.,10.,line);
            scalp=.34*smoothstep(-2.,24.,line)+.66*undercut;
        }
        let down=vesper_noise(s.uv*1160.);
        color=mix(color,dye*.47,scalp*mix(.62,1.,down));
        if !photo {
            let close=u.custom[7].y;
            let cheeks=vesper_gauss(mm,vec2(39.,1576.),vec2(25.,16.));
            let fleck=vesper_noise(uv*1.22);
            let freckle=smoothstep(.758,.961,fleck)*cheeks;
            let grainy=.068*(grain-.5)+.079*(fleck-.5);
            color*=vec3(1.,1.-.049*cheeks,1.-.019*cheeks);
            color*=vec3(1.+close*grainy)-vec3(.21,.37,.4)*freckle*close;
        }
        // One channel per baked crown. Shaved skin sees the entire sky.
        if AO_MAP && style!=3. {
            let group=i32(style)>>2u;
            let tile=vec2(f32(group&1),f32(group>>1u));
            let vis=textureSample(ao_map,ao_sampler,(s.uv+tile)*.5);
            color*=vis[i32(style)&3];
        }
    } else if kind==3. {
        color*=pow(pigment.rgb,vec3(2.1));
        if !photo {
            let p=s.uv1+s.uv2.x*vec2(.55,-.38);
            let mottling=vesper_noise(p*67.)-.5;
            let grain=vesper_noise(p*520.)-.5;
            let warm=smoothstep(.235,.59,abs(s.uv1.x));
            let joint=vesper_ridge(s.uv1.y-.54,.058)+vesper_ridge(s.uv1.y-1.24,.079)*warm;
            color*=vec3(1.+.07*mottling+.076*grain*u.custom[7].y)-vec3(.02,.17,.11)*joint;
        }
    } else if kind==2. {
        let radial=(s.uv-vec2(.5))/.203;
        let r=length(radial);
        let iris=smoothstep(.31,.39,r)*(1.-smoothstep(.87,1.02,r));
        // Use the incoming sky as a common exposure for both pupils,
        // independent of eye orientation and specular highlights.
        var light=vesper_luma(u.ambient.rgb);
        for(var i=0u;i<light_count();i++) {
            if light_type(i)==3. {light+=vesper_luma(u.light_color[i].rgb);}
        }
        let pupil=mix(.545,.34,smoothstep(.15,1.24,light));
        let open=smoothstep(pupil-.042,pupil+.042,r);
        let upper=smoothstep(-.56,.62,radial.y+.13*radial.x*radial.x);
        let tint=mix(vec3(.79),pow(pigment.rgb,vec3(2.1))*.54,iris);
        color*=tint*(1.-.24*upper)*mix(.042,1.,open);
    } else if pigment.w==2. || pigment.w==5. {
        let value=vesper_luma(color);
        let scale=select(49.,22.,kind==7. || kind==6.);
        let shade=clamp(value*scale,.11,2.6);
        let tint=srgb_input(pigment.rgb);
        color=tint*shade*select(1.,.73,pigment.w==5.);
        if kind==4. || kind==5. {
            vesper_strands=vesper_fibers(s.uv)*u.custom[7].y;
            // Tight curls scatter in multiple directions. The locs have a
            // helically banded grain around each guide instead of long streaks.
            let cut=u.custom[8].w;
            if cut==7. || cut==9. || cut==12. {
                let close=u.custom[7].y;
                let arc=vec2(s.uv.x,s.uv.y*2.);
                let coil=vesper_noise(arc*vec2(39.,80.))-.5;
                let crimp=sin(205.*s.uv.y+18.*s.uv.x+3.*coil);
                vesper_strands=.34*vesper_strands+close*(.73*coil+.14*crimp);
            }
            let depth=1.-.29*(1.-smoothstep(.0,.18,s.uv.y));
            let value=mix(shade,.62+shade*.36,.35);
            color=tint*value*depth*exp(vesper_strands*1.06);
            // A photographed haircut has its own strands, too fine to see across the pit. Its
            // linear .5 is the dye.
            if EMISSIVE_MAP && u.custom[7].y>0. {
                let hair=vesper_crown(s);
                let strand=clamp(log(max(hair.x,.02)/max(hair.y,.02)),-1.2,1.2);
                vesper_strands=mix(vesper_strands,strand,hair.z);
                color=mix(color,tint*2.*hair.x,hair.z);
            }
        } else if kind==7. || pigment.w==5. {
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
        // Only a photographed fabric fills a cloth's emissive slot. Its
        // linear .5 is the dye, as with skin.
        if EMISSIVE_MAP && (kind!=8. || u.custom[7].y>0.) {
            let cloth=vesper_fabric(s);
            // Shirts and jeans have their folds in green and blue.
            let folded=kind==8. || (kind==9. && u.custom[8].w==0.);
            color*=2.*select(cloth,cloth.rrr,folded);
            vesper_folds=select(vec2(0.),2.*cloth.gb-1.,folded);
        }
    }
    vesper_film=vesper_exposure(s,color,kind);
    if kind==1. || kind==3. {vesper_scatter(s.uv);}
    return vec4(vesper_film.color*vesper_own,base.a);
}

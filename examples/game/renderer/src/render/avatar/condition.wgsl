// Appearance is sampled in the neutral pose. The same field follows a
// shoulder through a swing, a blink and a change in the player's build.
// Lengths are in metres. Density and gloss are independent of skin tone.
struct VesperFilm {
    color:vec3<f32>,
    height:f32,
    rough:f32,
    moisture:f32,
    occlusion:f32,
}
var<private> vesper_film:VesperFilm;

// Distinct droplet sizes with a clear border around each cell. Gradients
// of the cap feed the same surface normal as the base material.
fn vesper_beads(p:vec2<f32>,wet:f32)->f32 {
    let cell=floor(p);
    let k=vesper_hash(cell);
    let offset=vec2(vesper_hash(cell+47.),vesper_hash(cell-15.));
    let r=.055+.16*k;
    let q=(fract(p)-.5+(offset-.5)*.51)/r;
    let cap=max(0.,1.-dot(q,q));
    return cap*cap*(.3+.7*k)*smoothstep(1.10,1.23,wet*.55+k*.9);
}

fn vesper_mark(film:VesperFilm,p:vec3<f32>,face:bool,coarse:f32,fine:f32)->VesperFilm {
    var f=film;
    let zones=u.custom[1];
    let front=select(zones.y,zones.x,p.x>0.);
    let back=select(zones.w,zones.z,p.x>0.);
    let sign_x=sign(p.x);
    let mm=vec2(abs(p.x),p.y)*1000.;
    let jitter=coarse*2.1+fine*.94;
    let local=mm+vec2(jitter,coarse-jitter);
    var force=front;
    var bruise=0.;
    var swell=0.;
    var line=0.;
    if face {
        let socket=vec2(36.,1592.+sign_x*1.8);
        let cheek=vec2(45.,1580.+sign_x*2.);
        let ridge=vec2(47.,1610.);
        let eye=vesper_gauss(local,socket,vec2(18.,8.));
        let cheekbone=vesper_gauss(local,cheek,vec2(16.,11.));
        let arch=vesper_gauss(local,ridge,vec2(13.,8.));
        bruise=eye*.98+cheekbone*.62+arch*.57;
        swell=vesper_gauss(local,cheek+vec2(-3.,3.),vec2(20.,15.))+.51*arch;
        // A split brow on one side, a tapered cheek abrasion on the other.
        let a=select(ridge,cheek,p.x>0.);
        let d=mm-a;
        let along=vesper_ridge(d.x,select(7.6,12.4,p.x>0.));
        let across=d.y-d.x*select(-.9,.62,p.x>0.)+.49*jitter+.019*d.x*d.x;
        line=along*vesper_ridge(across,1.09)*(.92+.37*fine);
        line+=along*.46*vesper_ridge(across+2.28+.13*d.x,.61);
    } else {
        let outside=smoothstep(0.,.021,abs(p.x));
        let fore=smoothstep(-.018,.046,p.z);
        force=mix(back,front,fore)*outside;
        let upper=vesper_gauss(local,vec2(252.,1401.),vec2(53.,48.));
        let elbow=vesper_gauss(local,vec2(416.,1263.),vec2(46.,49.));
        let rib=vesper_gauss(local,vec2(112.,1292.),vec2(63.,89.));
        let spine=vesper_gauss(local,vec2(54.,1490.),vec2(66.,63.))*(1.-fore);
        swell=upper+elbow+rib+spine;
        bruise=swell*(.44+.62*vesper_noise(mm*.022));
        let scrape=mm.y-.49*mm.x+jitter-1058.;
        line=elbow*(vesper_ridge(scrape,2.1)+.79*vesper_ridge(scrape-6.,1.4));
    }
    let inflammation=smoothstep(.0,.72,force)*clamp(swell*(1.+.51*coarse+.22*fine),0.,1.);
    let tint=clamp(bruise*(1.+.38*coarse+.19*fine)*force,0.,1.);
    let cut=clamp(line*smoothstep(.3,.84,force),0.,1.);
    let pigment=mix(vec3(.75,.53,.25),vec3(.42,.13,.36),smoothstep(.11,.8,force));
    f.color*=mix(vec3(1.),vec3(1.09,.50,.47),inflammation);
    f.color=mix(f.color,f.color*pigment+vec3(.007,.001,.0045),tint);
    f.color=mix(f.color,vec3(.091,.0034,.0025),cut);
    f.rough-=.039*inflammation+.13*cut;
    f.height+=.00087*inflammation-.00038*cut;
    return f;
}

// Damage to an equipped item stays on that item after it is put away.
// Flag 1/2 selects the side, 4 a washable deposit, 8 a lasting scorch.
fn vesper_scuff(film:VesperFilm,p:vec3<f32>,kind:f32,flags:u32,coarse:f32,fine:f32)->VesperFilm {
    var f=film;
    let slot=u.custom[9].w;
    let metal=kind==13.;
    let hard=metal || kind==12.;
    let hit_left=(flags&1u)!=0u;
    let hit_right=(flags&2u)!=0u;
    let side=select(hit_right,hit_left,p.x>0.);
    let mark=select(side,hit_left || hit_right,slot==7. || kind==14.);
    let arm=abs(p.x);
    let surf=vec2(arm,p.y);
    var center=vec2(.104,1.336+sign(p.x)*.058);
    var angle=.69;
    if slot==1. {
        center=vec2(.136,.706+sign(p.x)*.087);
        angle=-.32;
    } else if slot==3. {
        center=select(vec2(.110,1.506),vec2(.14,1.248),kind==14.);
    } else if slot==4. {
        center=vec2(.14,1.041);
    } else if slot==5. {
        center=select(vec2(.077,1.377),vec2(.277,1.478),arm>.185);
        angle=-.68;
    } else if slot==6. {
        center=vec2(.479,1.205);
        angle=1.08;
    } else if slot==7. {
        center=vec2(.639,1.271);
        angle=select(-.76,.67,hit_left);
    }
    let d=surf-center;
    let along=d.x+angle*d.y;
    let t=d.y-angle*d.x+.015*p.z;
    let grain=.0034*coarse+.0021*fine;
    let width=select(.0044,.002,hard);
    let length=select(.091,.165,metal);
    let line=t+grain*select(1.,.31,hard)+.002*sin(along*41.);
    let shell=vesper_ridge(along,length);
    let cut=vesper_ridge(line,width)*shell;
    let slash=vesper_ridge(line-.021+.13*along,width*.63)*vesper_ridge(along+.015,length*.74);
    let edge=vesper_ridge(abs(line)-width*1.36,width*.55)*shell;
    let thread=smoothstep(-.73,-.08,sin(1450.*along)+.63*fine);
    let wound=min(1.,cut+slash);
    let worn=clamp(shell*vesper_ridge(line,.03)*(.55+.78*fine),0.,1.);
    if mark {
        if hard {
            f.color=mix(f.color,select(vec3(.22,.103,.058),vec3(.63,.59,.49),metal),worn*.29+wound*.64);
            f.color*=1.-.53*edge-.13*slash;
            f.rough+=worn*.19-wound*.082;
            f.height+=.00049*edge-.00098*wound;
        } else {
            let fade=vec3(.29,.215,.158)+f.color*.61;
            f.color=mix(f.color,fade,.43*worn+.34*edge);
            f.color*=1.-.90*smoothstep(.04,.78,wound);
            f.color+=vec3(.29,.218,.149)*edge*thread;
            f.height+=.0017*edge-.003*wound+.00065*worn*fine;
            f.rough+=worn*.095;
        }
    }
    return f;
}

fn vesper_exposure(s:VertexOut,base:vec3<f32>,kind:f32)->VesperFilm {
    var f=VesperFilm(base,0.,0.,0.,0.);
    let water=u.custom[7].z;
    let sweat=u.custom[7].w;
    let near=u.custom[7].y;
    if kind>=4. && kind<=7. {
        f.moisture=water;
        if water>0. {
            let lock=vesper_noise(vec2(s.uv.x*86.,s.uv.y*3.1));
            f.color*=1.-water*(.32+.35*lock);
            f.rough-=.115*water;
        }
        return f;
    }
    let face=kind==1.;
    let skin=face || kind==3.;
    let textile=kind>=8. && kind<=14.;
    if !(skin || textile) {return f;}
    let flags=u32(max(0.,u.custom[9].z));
    let dirt=select(select(0.,1.,(flags&4u)!=0u),u.custom[9].x,skin);
    let soot=select(select(0.,1.,(flags&8u)!=0u),u.custom[9].y,skin);
    let injured=skin && any(u.custom[1]>vec4(0.));
    if !injured && (flags&3u)==0u && water+sweat+dirt+soot==0. {return f;}
    var p=vec3(s.uv1,s.uv2.x);
    if face {p=vec3((s.uv1.x-.5)*.18,1.47+.24*s.uv1.y,.128);}
    let pattern=vec2(p.x+.57*p.z,p.y-.28*p.z);
    let scale=select(1.,4.7,face);
    let broad=vesper_noise(pattern*scale*8.3);
    let coarse=vesper_noise(pattern*scale*39.)-.5;
    let fine=vesper_noise(pattern*scale*152.)-.5;
    let field=broad+.68*coarse+.24*fine;
    if injured {
        f=vesper_mark(f,p,face,coarse,fine);
    } else if textile && (flags&3u)!=0u {
        f=vesper_scuff(f,p,kind,flags,coarse,fine);
    }
    if dirt+soot>0. {
        let knees=vesper_ridge(p.y-.524,.13);
        let edge=1.-smoothstep(.0,.5,p.y);
        let cuff=smoothstep(.29,.4,abs(p.x));
        var area=.24+.31*knees+.61*edge+.23*cuff+.19*vesper_ridge(p.y-1.021,.12);
        if face {
            area=.12+.31*vesper_gauss(vec2(abs(p.x),p.y),vec2(.053,1.57),vec2(.039,.028));
        }
        let dust=dirt*clamp(.38*area+.79*smoothstep(.76,1.2,field+area*.55),0.,1.);
        let burnt=soot*smoothstep(.47,1.05,1.-broad+.81*coarse-.42*fine+.17*area);
        let loam=vec3(.079,.039,.019)*(.72+.82*fine+.5*coarse);
        f.color=mix(f.color,loam,dust);
        f.color=mix(f.color,f.color*vec3(.22,.149,.087)+vec3(.009,.008,.007),burnt*.91);
        f.height+=near*(.00034*dust+.00019*burnt)*(.62+fine);
        f.rough+=dust*.17+burnt*.14;
        f.occlusion=max(dust,burnt);
    }
    if water+sweat>0. {
        let head=vec2(abs(p.x),p.y);
        let flush=vesper_gauss(head,vec2(.042,1.58),vec2(.027,.026));
        let brow=vesper_gauss(head,vec2(.021,1.635),vec2(.059,.022));
        let chest=vesper_gauss(head,vec2(.002,1.496),vec2(.14,.191));
        let pits=vesper_gauss(head,vec2(.227,1.344),vec2(.064,.103));
        let effort=select(.61*chest+.94*pits,.59*flush+.89*brow,face);
        let damp=clamp(water+effort*sweat,0.,1.);
        let saturation=smoothstep(.055,.85,damp+(field-.5)*.57)*sqrt(damp);
        f.moisture=saturation;
        if skin {
            f.color*=mix(vec3(1.),vec3(1.07,.765,.68),sweat*flush);
            f.color*=1.-saturation*.107;
            f.rough-=saturation*(.184+.057*coarse);
        } else if kind!=13. {
            f.color*=1.-saturation*select(.47,.29,kind==12.);
            f.rough-=saturation*.174;
        }
        if near>0. && (skin || kind==13.) {
            let q=pattern*vec2(147.,113.);
            let streak=vesper_noise(vec2(q.x*1.43+coarse*.32,q.y*.139));
            let drops=vesper_beads(q,saturation)+.26*vesper_beads(q*1.96,saturation);
            let beads=drops*saturation*smoothstep(.03,.61,streak+broad*.31);
            let rivulet=water*smoothstep(.76,.96,streak)*smoothstep(.17,.68,broad);
            f.height+=.00038*beads+.000135*rivulet;
            f.rough-=.193*beads+.11*rivulet;
        }
    }
    return f;
}

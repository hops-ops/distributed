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
// How much a lock faces the eye. Its far side shows through the open root,
// and no light gets in there.
var<private> vesper_facing:f32;
fn vesper_fibers(uv:vec2<f32>)->f32 {
    let u=uv.x;
    let t=uv.y;
    let bend=.008*sin(6.1*t+u*21.)+.0036*sin(t*13.3+u*24.)+.002*sin(t*18.1-u*15.);
    let pitch=fwidth(u);
    let a=vesper_noise(vec2((u+bend)*31.,2.7*t))-.5;
    let b=vesper_noise(vec2((u+.81*bend)*101.,1.9*t))-.5;
    let c=vesper_noise(vec2((u+1.23*bend)*247.,3.2*t))-.5;
    return .6*a*(1.-smoothstep(.023,.055,pitch))
          +1.3*b*(1.-smoothstep(.004,.012,pitch))
          +1.5*c*(1.-smoothstep(.0014,.0042,pitch));
}

// The temporal pass of the pit adds up frames of one sample to a pixel, and moves each of them
// by another part of a pixel: so far up that the next 32 are spread evenly. Without that pass
// it is 0.
fn vesper_frame()->f32 {return select(.5*u.projection[2].y*u.frag_coord.y,0.,STAGE);}

// A single hair is drawn down the middle of a ribbon about three times as wide
// (vesper/strands.mjs). Take the exact part of the pixel it covers, so that a
// hair much thinner than a pixel is faint, and does not flicker. But frames that add up
// find the ribbon itself in so few of them, and need only know where the hair is.
fn vesper_hair(across:f32)->f32 {
    let x=abs(across*100.+1.);
    let reach=max(fwidth(across)*50.*f32(vesper_frame()==0.),1.e-4);
    let low=max(x-reach,-1.);
    let high=min(x+reach,1.);
    return clamp((min(high,.36)-max(low,-.36))/max(high-low,1.e-4),0.,1.);
}

// 1 while the hairs are so thin on the screen that not half of them are drawn, and 0 with
// all of them, as in a still picture (`Avatar::show`). A light hair over a dark gap flickers
// then: take in twice as much of the ribbon, and spread the highlight (surface.wgsl).
fn vesper_fine()->f32 {return clamp(2.*u.custom[7].y-4.,0.,1.);}

// The hairs of one ribbon (src/hair.rs): how much of the pixel they cover, and
// how bright they are. No two lie the same way or end at the same place. Hairs
// thinner than a pixel share it, and would flicker with all their contrast.
//
// Alpha-to-coverage gives a third of a pixel the same sample each time. So ten ribbons that
// cover a third each would hide no more than one, and the room shows through the hair. Of
// the hairs thinner than a pixel some are drawn as wide as one, and the others not at all:
// as many as together cover the same. Those are the same hairs in all frames that move, so
// nothing swims, and others in each frame of a still picture. (Stochastic pruning, as for
// whole ribbons in `Avatar::show`: Cook and others, Stochastic Simplification of Aggregate
// Detail, 2007.) A few fine ones are seen one by one, and stay faint.
fn vesper_ribbon_hairs(s:VertexOut)->vec2<f32> {
    let x=s.uv1.x;
    let t=s.uv1.y;
    let count=round(s.color.b*8.);
    let seed=round(s.color.g*4096.);
    // A ribbon of a few is thinner than a pixel (`vesper_hair`).
    let few=count<=3. && vesper_frame()!=0.;
    let reach=max(.5*(1.+vesper_fine())*fwidth(x)*f32(!few),1.e-4);
    // Where nothing is between them four go together, or it is a flat band.
    let solid=count>15.;
    let tones=select(count,count/4.,solid);
    // Curls leave gaps, and one sample to a pixel finds the sky in them. What is on the far
    // side of the head, where one sees its inside, closes them.
    let curls=(u.custom[8].w==7. || u.custom[8].w==9.) && vesper_frame()!=0.;
    if curls && dot(s.tangent.xyz,s.view_position)>0. {return vec2(1.,0.);}
    let wide=select(1.,1.8,curls && count>6.);
    var sum=vec2(0.);
    for(var i=0.;i<count;i+=1.) {
        let a=vesper_hash(vec2(seed,i));
        let tone=vesper_hash(vec2(seed,floor(i*tones/count)));
        let b=vesper_hash(vec2(i+9.,seed));
        let middle=(2.*i+1.+2.2*sin(6.3*(a+t*(.4+b))))/count-1.;
        var half=mix(.22,.5,b)*select(wide,3.,solid)/count*(1.-smoothstep(.36+.38*a,.62+.38*a,t))*smoothstep(.12*b,.12*b+.08,t);
        if count>3. && half>0. && half<reach {
            let turn=fract(vesper_hash(vec2(seed+.37,i+17.))+grain_turn()*(1.+2.*floor(8.*b)));
            half=reach*clamp(.5+4.*(half/reach-turn),0.,1.);
        }
        let part=max(0.,min(x+reach,middle+half)-max(x-reach,middle-half))/(2.*reach);
        sum+=part*vec2(1.,tone);
    }
    let tone=sum.y/max(sum.x,1.e-4)-.5;
    return vec2(min(sum.x,1.),tone/(1.+3.*tones*tones*reach*reach));
}

// A part of a pixel that is covered, as what its samples can tell. Four of them know only
// quarters: spread some of what is between them, in every frame of a still picture to other
// pixels. A single one is covered or not, and in so many of the frames. `layer` is another
// number for what lies behind: all that covers a third would else hide the same third.
fn vesper_covered(part:f32,layer:f32)->f32 {
    let grain=fract(52.9829189*fract(dot(floor(fragment_surface.clip.xy),vec2(.06711056,.00583715)))+grain_turn()+layer);
    if vesper_frame()!=0. {return step(grain+1.e-4,part);}
    return floor(part*4.+.2+.6*grain)*.25;
}

// How much of the skin the hair that grows on it hides. A photographed face has it as a
// layer (vesper/footage): red are brows and stubble, green is the beard, blue how light a
// hair is. The head has the first half of the atlas across and the second half down.
var<private> vesper_growth:f32;
// How much of the skin is under the hair of a portrait. Lamps shine on it from the side, past
// all that casts a shadow, and it must not gleam between the locks.
var<private> vesper_scalp:f32;

// A photograph of a part is in its emissive slot. A single pixel there stands for none,
// so that parts with and without one share a program (`Programs::dress`).
fn vesper_photographed()->bool {return EMISSIVE_MAP && textureDimensions(emissive_map).x>1u;}

// The light that comes out of a place of skin but fell nearby (scatter.rs).
var<private> vesper_glow:vec3<f32>;
// And the share of what fell a quarter of a millimetre away: closer than a texel of that.
var<private> vesper_soft:vec3<f32>;

// The light on the cheek, for the side of the nose that faces it.
var<private> vesper_beside:vec3<f32>;

// The fold behind the wing of the nose, which the mesh is too coarse for. It goes down behind
// the wing and round under it, crisp to the cheek and soft to the wing. In the atlas, mm from
// the middle of the face and down: there the side of the wing lies flat.
fn vesper_fold(uv:vec2<f32>)->f32 {
    let at=800.*vec2(abs(uv.x-.2497),.765-uv.y);
    let past=length(max(at-vec2(15.,0.),vec2(0.)))-4.9;
    let line=exp(-.5*vesper_sq(past/select(.45,1.3,past<0.)));
    return line*smoothstep(10.,19.,at.x)*smoothstep(-13.,-5.,at.y);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let kind=u.custom[7].x;
    turn_grain(fract(vesper_frame()+.5));
    let grown=PORTRAIT && kind==5. && u.custom[7].y>=2.;
    let single=s.uv.x<0. && !grown;
    // The opaque path resets alpha after its discard test. Preserve the
    // filtered mask for multisample coverage in the output hook.
    vesper_coverage=base.a;
    // The locks are cut at the same place as in any other viewer, but smoothly.
    if kind==4. {vesper_coverage=clamp((base.a-.38)/max(fwidth(base.a),.02)+.5,0.,1.);}
    if (kind==5. && !grown) || kind==6. {
        // Ribbons are a fraction of a pixel wide where a pixel is a millimetre
        // or more. The solid hair and the painted brows are enough there.
        let pixel=min(length(dpdx(s.view_position)),length(dpdy(s.view_position)));
        let hair=vesper_hair(s.uv.x)*select(1.-smoothstep(.0009,.0021,pixel),1.,PORTRAIT && vesper_frame()!=0.);
        // The ribbons with many hairs start at different heights, not at a line.
        let start=.13*vesper_noise(vec2(s.uv.x*61.,3.));
        let mask=smoothstep(.12,.75,base.a)*smoothstep(start,start+.05,s.uv.y);
        vesper_coverage=select(mask,hair,single);
        if kind==6. && u.custom[8].w==1. {
            // A strip in the tone of the hairs over it. In a portrait it is a black bar.
            if PORTRAIT {discard;}
            vesper_coverage=mix(.25,1.,smoothstep(.0003,.0015,pixel));
        }
    }
    var hairs=vec2(0.);
    if grown {
        hairs=vesper_ribbon_hairs(s);
        vesper_coverage=vesper_covered(hairs.x,vesper_hash(s.color.gb));
        // Much of a ribbon is between its hairs or past their ends, and needs no light.
        if vesper_coverage==0. {discard;}
        receiver_normal=(vec4(s.tangent.xyz,0.)*u.view).xyz;
    }
    let pigment=u.custom[6];
    var color=base.rgb;
    // Only a photographed skin fills the emissive slot (vesper/attach.mjs).
    // Its linear .5 is the chosen tone. It replaces the paint skipped below.
    let photo=(kind==1. || kind==3.) && vesper_photographed();
    if photo {color*=2.;}
    if PORTRAIT && kind==1. {
        // What light there is in a nostril has been through flesh.
        color*=mix(vec3(1.6,.78,.62),vec3(1.),smoothstep(.08,.3,s.color.r));
        color*=mix(vec3(1.),vec3(.52,.38,.34),vesper_fold(s.uv));
    }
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
            // Dark hair was photographed. Fair hair lets the skin through, most where it
            // is thin, and is darker on a face than on a head.
            let pale=dot(dye,vec3(.2126,.7152,.0722));
            let fair=1.-.45*sqrt(pale);
            var stubble=grown.r;
            // On a portrait the hair along the hairline grows (src/hair), but not on a shaved
            // head. The photographed skin is lighter there, so what is left of the paint is its
            // tone, without clouds. All that is painted from 18 mm below the line on is a brow.
            if PORTRAIT && u.custom[8].w!=3. && u.custom[8].w!=5. {
                let even=textureSampleLevel(emissive_map,emissive_sampler,vec2(2.*s.uv.x,2.*s.uv.y-1.),5.).r;
                stubble=mix(stubble,even,smoothstep(-18.,-10.,s.uv2.y)*(1.-smoothstep(14.,36.,s.uv2.y)));
            }
            vesper_growth=fair*pow(max(stubble,grown.g*f32(pigment.w==6.)),1.+2.*pale);
            // Between the single hairs of a brow the skin is darker than a photograph resolves.
            if PORTRAIT && s.uv2.y<0. && stubble>grown.g {
                vesper_growth+=vesper_growth*vesper_growth*(1.-vesper_growth);
            }
            color=mix(color,2.6*fair*grown.b*dye,vesper_growth);
            if PORTRAIT && pigment.w==9. {
                // So does the beard. Little light gets down to the skin between its hairs. From
                // far away this is most of the tone of a beard. A moustache is narrow, and dark
                // from its edge.
                let lip=(1.-smoothstep(28.,36.,abs(uv.x-90.)))*smoothstep(54.,62.,uv.y);
                let under=smoothstep(mix(-6.,-2.,lip),mix(16.,6.,lip),s.uv2.x);
                color*=1.-under*vec3(.68,.73,.75);
                vesper_growth=max(vesper_growth,.7*under);
            }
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
        var scalp=smoothstep(-6.,8.,line)*.86;
        // Hair grows on that of a portrait, and at the hairline the skin is seen between them.
        if PORTRAIT && u.custom[7].y>0. && style!=3. && style!=5. {
            vesper_scalp=smoothstep(4.,30.,s.uv2.y);
            scalp=vesper_scalp*.8;
        }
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
            var vis=textureSample(ao_map,ao_sampler,(s.uv+tile)*.5);
            // Baked under whole locks. Hair has no such edges, neither where it begins nor
            // where a lock ends on the skin.
            if PORTRAIT {vis=textureSampleLevel(ao_map,ao_sampler,(s.uv+tile)*.5,4.);}
            let open=vis[i32(style)&3];
            color*=mix(open,1.,select(0.,1.-smoothstep(2.,30.,line),PORTRAIT));
            if PORTRAIT {combed=.6*vesper_scalp*(1.-smoothstep(.6,.95,open));}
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
        color=vesper_look(s,color,pigment.rgb);
    } else if pigment.w==2. || pigment.w==5. {
        let value=vesper_luma(color);
        let scale=select(49.,22.,kind==7. || kind==6.);
        let tint=srgb_input(pigment.rgb);
        // Light goes on from one fair hair to the next, and a dark one keeps it. What is baked
        // for the inside is right for dark hair, and was black holes in grey curls and braids.
        // The lamps of the creator are wide and fill them.
        let passes=select(min(1.45*vesper_luma(tint),.72),0.,STAGE);
        let shade=pow(clamp(select(value*scale,s.color.r*5.,grown),.11,2.6),1.-passes);
        color=tint*shade*select(1.,select(.73,1.9,single),pigment.w==5.);
        if kind==4. || kind==5. {
            if grown {vesper_strands=1.8*hairs.y;} else {vesper_strands=vesper_fibers(s.uv)*u.custom[7].y;}
            // Tight curls scatter in multiple directions. The locs have a
            // helically banded grain around each guide instead of long streaks.
            let cut=u.custom[8].w;
            if !grown && (cut==7. || cut==9. || cut==12.) {
                let close=u.custom[7].y;
                let arc=vec2(s.uv.x,s.uv.y*2.);
                let coil=vesper_noise(arc*vec2(39.,80.))-.5;
                let crimp=sin(205.*s.uv.y+18.*s.uv.x+3.*coil);
                vesper_strands=.34*vesper_strands+close*(.73*coil+.14*crimp);
            }
            let depth=1.-.29*(1.-smoothstep(.0,.18,s.uv.y));
            let value=mix(shade,.62+shade*.36,.35);
            color=tint*value*depth*exp(vesper_strands*1.06);
            vesper_facing=1.;
            if kind==4. {vesper_facing=smoothstep(-.45,0.,dot(normalize(s.normal),normalize(-s.view_position)));}
            if grown {vesper_facing=smoothstep(-.45,0.,dot(normalize(s.tangent.xyz),normalize(-s.view_position)));}
            vesper_facing=mix(vesper_facing,1.,passes);
            color*=mix(.4,1.,vesper_facing);
            // No two hairs beside each other have the same color.
            if grown {color*=.72*mix(vec3(1.2,.98,.78),vec3(.92,.96,1.),vesper_hash(s.color.gb));}
            // A loc in a portrait: not at its root, where the hair spreads.
            if PORTRAIT && kind==4. && u.custom[7].y==2. {
                vesper_coverage*=smoothstep(.06,.16,s.uv.y+.06*vesper_strands);
            }
            if single {color=tint*shade*mix(.62,1.,smoothstep(0.,.3,s.uv.y));}
        } else if u.custom[8].w==2. {
            // Lashes are nearly black, whatever the color of the hair, and brown where they
            // are thin.
            color=mix(vec3(.018,.012,.009)+.04*tint,vec3(.045,.027,.017)+.08*tint,s.uv.y)*select(1.,.45,PORTRAIT);
        } else if (kind==7. || pigment.w==5.) && !single {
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
        // linear .5 is the dye, as with skin. Its hues belong to the dye it
        // was photographed in, so another one takes only its light and dark,
        // and a pale one little of that: it is near white cotton already.
        if vesper_photographed() {
            // The photograph fades less than worn denim does, so deepen it.
            let cloth=pow(2.*vesper_fabric(s),vec3(1.6));
            let worn=mix(vesper_luma(cloth),1.,min(1.4*vesper_luma(color),1.));
            color*=select(vec3(worn),cloth,pigment.w==8.);
        }
        // Rubbed cloth is white thread by thread: the ribs run on through it.
        let thread=base.g/max(s.color.g,.01);
        color=mix(color,max(color,vec3(.66,.69,.72)*thread),vesper_weave.cotton);
        // Thread is sewn in after the dye.
        color=mix(color,vesper_weave.thread.rgb,vesper_weave.thread.a);
    }
    // With one sample to a pixel the engine has no use for a mask.
    if !grown && kind>=4. && kind<=7. && vesper_frame()!=0. {
        vesper_coverage=vesper_covered(select(vesper_coverage,.62,kind==7.),0.);
        if vesper_coverage==0. {discard;}
    }
    vesper_film=vesper_exposure(s,color,kind);
    if kind==1. || kind==3. {vesper_scatter(s.uv);}
    return vec4(vesper_film.color*vesper_own,base.a);
}

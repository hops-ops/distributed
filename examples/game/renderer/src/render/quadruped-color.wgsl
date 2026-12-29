fn has_coat(j:i32,t:f32)->bool {
    // The second UV interval on the foot is bare skin and claws.
    if j>=14 && j<=17 {return u.custom[0].x!=5. && t<1.5;}
    return j<4 || j==6 || j==7 || j==22;
}
// The tabby's pale hair below the eyes would leave two white wedges
// on a tuxedo cat. Carry one asymmetrical blaze up from the bib instead.
fn tuxedo(s:VertexOut,bib:f32,spread:f32)->f32 {
    let p=vec3(s.uv1,s.uv2.x);
    let lock=s.uv2.y>=0.;
    let height=select(p.y,p.z,lock);
    let cheek=bib*(1.-smoothstep(.547,.587,height));
    if lock || p.x<=.402 {return cheek;}
    let bridge=abs(p.z-.0041*sin(p.y*67.)-.0021);
    let pad=p.y+.329*bridge+.122*(.545-p.x);
    let wave=.0027*sin(p.z*213.+p.x*93.)+.0021*sin(p.z*109.-p.y*149.);
    let hair=vec2(p.z-.37*p.x+.13*p.y,p.y-.68*p.x);
    let fine=comb(hair*vec2(562.,79.))*(1.-smoothstep(.00076,.0032,spread));
    let edge=wave+.0067*fine;
    let lip=1.-smoothstep(.582,.605,pad+edge);
    let stripe=1.-smoothstep(.64,.663,p.y+2.23*bridge+edge);
    return mix(cheek,max(lip,stripe),smoothstep(.402,.477,p.x));
}

// The mesh stores pigment in linear light. Keep its painted stripe and
// saddle boundaries, the darker roots and the original grain of each lock.
// A single species mesh can serve players with different coats side by side.
fn coat_pigment(j:i32,c:vec3<f32>,s:VertexOut,spread:f32)->vec3<f32>{
    let info=u.custom[0];
    let coat=i32(fract(info.y)*4.);
    if coat==0 {return c;}
    let dog=info.x==3.;
    let cat=info.x==4.;
    let y=dot(c,vec3(.25,.65,.10));
    let cream=smoothstep(.33,.62,c.b/max(c.r,.001))*smoothstep(.115,.40,y);
    var outc=c;
    if dog {
        let tan=smoothstep(.18,.51,(c.r-c.b)/max(c.r,.001));
        let soot=vec3(.033,.042,.060)*(.24+5.5*y);
        let wheat=vec3(.66,.41,.205)*(.18+1.36*y);
        if coat==1 {
            // Deep black saddle and muzzle, biscuit cheeks and lower legs.
            outc=mix(soot,wheat,tan*smoothstep(.145,.54,y));
        } else {
            // A pale coat with a smoky saddle and dark points.
            let frost=vec3(.94,.91,.86)*(.52+.66*y);
            let slate=vec3(.305,.355,.405)*(.39+4.6*y);
            outc=mix(slate,frost,max(tan*smoothstep(.007,.142,y),cream));
        }
    } else if cat {
        var white=max(cream,smoothstep(.44,.70,c.g));
        if coat==1 {
            // Silver mackerel. Preserve the dark bars in the tail and flanks.
            outc=vec3(.78,.84,.93)*pow(y,.85);
        } else {
            // Tuxedo. Leave a little of the stripe in the charcoal guard hairs.
            outc=vec3(.017,.018,.021)*(.398+1.032*y);
            if j==2 {white=tuxedo(s,white,spread);}
        }
        outc=mix(outc,vec3(.95,.91,.84)*(.24+.89*y),white);
    } else {
        if coat==1 {
            let oat=vec3(.93,.84,.67)*(.40+.76*sqrt(y));
            outc=mix(vec3(.32,.19,.106),oat,smoothstep(.014,.12,y));
        } else {
            let steel=vec3(.031,.041,.054)*(.52+2.7*y);
            outc=mix(steel,vec3(.77,.79,.80)*(.15+y),smoothstep(.19,.50,c.g));
        }
    }
    // Keep warm skin in the ears and mouth, and dark seams.
    let skin=smoothstep(.13,.30,c.r-c.g)*smoothstep(.47,.81,c.b/max(c.g,.001));
    let preserve=select(0.,skin,j==3 || j==6);
    return mix(c,outc,(1.-preserve)*smoothstep(.002,.021,y));
}

fn transform_vertex_normal(n:vec3<f32>)->vec3<f32>{
    var dir=n;
    if round(joint_uv.x)==4. {
        // As the cornea recedes, flatten its slope toward the plane of
        // the socket before applying the head and neck rotations.
        let axis=eye_axis[i32(u.custom[0].x)-3]*vec3(1.,1.,sign(bind_point.z));
        dir=mix(n,axis,.76*u.custom[2].w);
    }
    let delta=pose_point(bind_point+.002*dir,joint_uv)-posed_point;
    return delta*inverseSqrt(max(1.e-18,dot(delta,delta)));
}

// Lay several lengths of hair over one another. Coordinates are metres
// in the rest pose. Fade only the frequencies finer than a screen pixel.
fn undercoat(q:vec2<f32>,footprint:f32)->f32 {
    let drift=.0021*sin(q.y*57.+q.x*18.)+.0015*sin(q.x*59.-q.y*41.);
    let tuft=q+vec2(drift,0.);
    let strand=tuft+vec2(.00065*sin(q.x*147.+q.y*74.),0.);
    var clumps=0.;
    if damp>.01 {
        let ridge=comb(tuft*vec2(66.,10.));
        clumps=.51*damp*ridge*(1.-smoothstep(.008,.021,footprint));
    }
    return clumps+comb(strand*vec2(942.,68.))*.93*(1.-smoothstep(.00055,.0022,footprint))+
           comb(tuft*vec2(402.,34.))*.61*(1.-smoothstep(.0014,.0048,footprint))+
           comb(q*vec2(142.,19.))*.36*(1.-smoothstep(.004,.013,footprint));
}

// Lay the hairs down the shins. Wrap the grain around the axis of
// each segment in the same bind pose that drives the foot solver.
fn leg_grain(p:vec3<f32>,width:f32)->f32 {
    let breed=i32(u.custom[0].x)-3;
    let r=breed*4+select(0,2,p.x<0.);
    let hip=leg_bind[r];
    let heel=leg_bind[r+1];
    let ankle=mix(heel.z,heel.x,saturate((p.y-heel.w)/(heel.y-heel.w)));
    let knee=mix(ankle,hip.z,saturate((p.y-heel.y)/(hip.w-heel.y)));
    let x=mix(knee,hip.x,saturate((p.y-hip.w)/(hip.y-hip.w)));
    let local=vec2(p.x-x,abs(p.z)-half_track[breed]);
    let angle=atan2(local.x,abs(local.y)+.001);
    let scale=.037+.025*smoothstep(heel.y,hip.y,p.y);
    let sweep=angle*scale+.032*p.y+.11*local.y;
    return undercoat(vec2(sweep,p.y)*1.72,width*1.72);
}

fn grain(s:VertexOut,part:i32,p:vec3<f32>,width:f32)->f32 {
    let cat=u.custom[0].x==4.;
    let goat=u.custom[0].x==5.;
    let z=abs(p.z);
    if part==0 {
        let y=p.y-select(select(.48,.39,cat),.493,goat);
        let fall=smoothstep(.006,.147,z);
        let back=.159*atan2(y,z+.001)-.348*fall*p.x;
        let bib=.14*atan2(z,p.x-.235);
        let breast=smoothstep(.198,.369,p.x-.26*z);
        // Sweep from the cheek across the top of the collar. Below
        // the band the longer guard hairs fall down the chest.
        let band=select(select(.625,.511,cat),.681,goat);
        let rise=p.y+.28*(p.x-.303)-band;
        let turn=smoothstep(-.021,.05,rise)*smoothstep(.046,.113,z);
        let down=max(breast,s.uv.y)*(1.-turn);
        let leg=clamp(2.5*s.uv.x,0.,1.);
        let flank=undercoat(vec2(back,p.x),width);
        let mane=undercoat(vec2(bib-.088*p.y,p.y),width);
        let body=mix(flank,mane,down);
        if leg==0. {return body;}
        return mix(body,leg_grain(p,width),leg);
    }
    if part>=14 && part<=17 {
        let breed=i32(u.custom[0].x)-3;
        let ankle=leg_bind[breed*4+select(1,3,p.x<0.)];
        let radial=vec2(p.x-ankle.z+.051,z-half_track[breed]);
        let fan=.097*atan2(radial.y,radial.x);
        let digits=undercoat(vec2(fan,length(radial)-p.y)*1.65,width*1.65);
        let bridge=smoothstep(.032,.064,p.y-.14*abs(radial.y));
        return mix(.75*digits,leg_grain(p,width),bridge)*smoothstep(.013,.029,p.y);
    }
    if part==6 {
        let chin=vec2(p.z-.17*p.x,p.y+.36*p.x);
        return .71*undercoat(chin*vec2(1.25,1.62),width);
    }
    if part==2 {
        let brow=select(select(.755,.631,cat),.835,goat);
        let rise=p.y-brow;
        // Hair lies up the nose, divides over the eyes and fans out
        // through the cheeks. Blend grains, never the UVs, at each whorl.
        let forward=smoothstep(.366,.531,p.x);
        let bridge=p.y-.59*p.x;
        let fan=(.49-.26*smoothstep(-.061,.046,rise));
        let across=p.z*(1.-.16*smoothstep(-.04,.11,rise));
        let crown=vec2(across+.019*p.x,bridge);
        let pad=vec2(p.y+fan*z-.191*p.x,z-.62*p.x);
        let side=vec2(p.y-.397*p.x+.29*z,p.x);
        let down=smoothstep(-.006,.083,-rise);
        let end=select(select(.614,.536,cat),.599,goat);
        let split=smoothstep(.014,.059,z+.39*max(0.,p.x-end));
        let fine=smoothstep(.428,.548,p.x);
        // Filter across the growth direction of each patch. The hair
        // on the bridge and pads is shorter and denser than the ruff.
        let under=undercoat(crown*vec2(1.32,2.13),1.32*width);
        let away=undercoat(pad*vec2(1.42,2.31),1.42*width);
        let ruff=undercoat(side*vec2(1.07,1.26),1.07*width);
        let faces=mix(under,away,split*max(down,.56));
        let spot=comb(vec2(p.y+p.x*.71,p.z)*vec2(1067.,839.));
        return mix(ruff,faces,forward)+spot*.36*fine*(1.-smoothstep(.00082,.0022,1.25*width));
    }
    let around=(s.uv.x-round(s.uv.x))*1.25;
    let scale=select(vec2(.337,.19),vec2(.32,.62),part==7);
    return undercoat(vec2(around,s.uv.y)*scale,width);
}

// Coordinates run from the inner to outer corner on each eye. A glance
// moves both pupils in the same physical direction. Lids stay attached to
// the socket and cover the iris from above and below, including reflections.
var<private> cornea:f32;
var<private> catchlight:f32;
var<private> lid_light:f32;
fn eye_color(s:VertexOut,skin:vec3<f32>,width:f32,spread:f32)->vec3<f32>{
    let info=u.custom[0];
    let cat=info.x==4.;
    let goat=info.x==5.;
    let side=sign(s.uv2.x);
    let a=clamp(2.5*(s.uv.x-4.),-1.,1.);
    let h=s.uv.y*2.-1.;
    let arch=pow(max(0.,1.-a*a),.70);
    let tilt=select(select(.195,.194,cat),.11,goat);
    let b=h*arch+tilt*a;
    let blink=clamp(u.custom[2].w,0.,1.);
    let narrowing=select(select(.223,.131,cat),.157,goat);
    let closed=.115-.397*arch+.067*a;
    // Dogs have a higher inner brow. The cat's eye opens toward
    // the temple, and the goat looks out under a flatter upper lid.
    let lift=select(select(.096,-.056,cat),.039,goat)*a;
    let inner=1.-smoothstep(-.86,-.19,a);
    let upper=mix(.877-lift-narrowing+.29*u.custom[13].w-.083*inner,closed-.01,blink);
    let lower=mix(-.84+.133*a+.39*narrowing+.108*inner,closed+.014,blink);
    let margin=min(upper-h,h-lower);
    let water=min(margin*arch,.95-abs(a));
    let aa=clamp(1.9*width,.018,.113);
    cornea=smoothstep(-aa,aa,water)*(1.-smoothstep(.94,1.,blink));
    // Continue the short hair on the cheek and brow over the moving
    // lids. Keep the waterline narrow even when the two edges meet.
    let p=vec3(s.uv1,s.uv2.x);
    damp=coat_water(2,p.y);
    let dry=1.-.622*damp-.168*smoothstep(.50,.94,damp);
    let hair=grain(s,2,p,spread);
    let liner=vec3(.012,.006,.005);
    let seam=smoothstep(-.164-aa,-.044+aa,water);
    let crease=1.-smoothstep(.028,.19,abs(h-upper-.253)*arch);
    let fold=1.-.22*crease*(1.-blink)-.27*smoothstep(-.41,-.08,water);
    let color_lid=coat_pigment(2,skin,s,spread)*max(.28,.98+.9*hair);
    let lid=mix(color_lid*fold*dry,liner,seam);
    fibre_height=(1.-cornea)*(.00039*hair-.00064*seam);
    let point=vec2(a,b+.012*(1.-a*a));
    let canthus=1.-smoothstep(.02,.16,length(point+vec2(.944,.19)));
    let ahead=select(select(.137,.043,cat),.03,goat);
    let glance=vec2(.53*side*u.custom[12].w,select(1.29,.42,goat)*u.custom[13].w);
    let look=point+vec2(ahead,0.)-glance;
    let iris=look*select(select(vec2(1.127,.895),vec2(1.157,.992),cat),vec2(1.13,.985),goat);
    let coat=i32(fract(info.y)*4.);
    let dark=max(evening(),.71*indoors(s.position));
    let surprise=clamp(abs(info.w),0.,1.);
    let radius=length(iris);
    let angle=atan2(iris.y,iris.x+.00001);
    let rays=comb(vec2(angle*31.,radius*3.4))+.65*comb(vec2(angle*13.,radius*5.1));
    let limbus=1.-smoothstep(.784,.995,radius+.035*rays);
    let honey=select(vec3(.193,.065,.017),vec3(.273,.166,.075),coat==2);
    let moss=select(select(vec3(.24,.368,.15),vec3(.084,.297,.379),coat==1),vec3(.417,.263,.067),coat==2);
    let topaz=vec3(.426,.208,.053);
    let shade=select(select(honey,moss,cat),topaz,goat);
    let fibers=(.9+.78*rays*(1.-smoothstep(.021,.084,width)))*(.75+.29*radius);
    let glow=1.-.54*smoothstep(-.53,.73,iris.y);
    let hood=smoothstep(-.086,.73,(upper-h)*arch);
    lid_light=hood*smoothstep(-.01,.26,water);
    let color=shade*fibers*glow*(.14+.86*hood);
    let ring=1.-smoothstep(.02,.103,abs(radius-.698+.071*rays));
    let glint=color*vec3(1.31,.94,.68)*ring*.23;
    let iris_ink=mix(vec3(.008,.005,.003),color+glint,limbus);
    let resting=select(.646,.337,cat);
    let pupil_size=mix(resting,.837,dark)+(.078+.054*dark)*surprise;
    var pupil=length(iris/vec2(pupil_size,select(.681,.757,cat)+.11*dark));
    if goat {
        // A grazing goat counter-rotates the eye inside the socket.
        // The horizontal axis of this eye plane points toward the ear.
        let pitch=clamp(u.custom[2].x+u.custom[2].y,-.91,.91);
        let q=abs(animal_turn(iris,-pitch)/vec2(.869,.253+.19*dark));
        pupil=pow(dot(q*q,q*q),.25)+.074*rays;
    }
    let black=1.-smoothstep(.91-aa,1.+aa,pupil);
    let pupil_ink=mix(iris_ink,vec3(.0027,.0019,.0032),black);
    let rim=1.-smoothstep(0.,.068+aa,water);
    let red=mix(vec3(.106,.043,.035),vec3(.06,.02,.018),canthus);
    let eye=mix(pupil_ink,red,max(canthus*.89,.46*rim));
    // A broad reflected patch of sky with a bright glint on its edge.
    // Anchor to the dome, independent of pupil motion and eye colour.
    let light=vec2(a+.236*side+.133,b-select(.25,.319,goat));
    let flare=length(light*vec2(1.14,.909));
    let pin=length(light+vec2(.162*side,.051));
    let line=1.-smoothstep(.003,.046,abs(water-.048));
    catchlight=cornea*(1.05*(1.-smoothstep(.018,.094+aa,flare))+
               .42*(1.-smoothstep(.007,.047+aa,pin))+.121*line*smoothstep(0.,.62,-b));
    return mix(lid,eye,cornea);
}

// The philtrum and lip split lie on the moving skin, including the
// cleft between the two cat whisker pads. Width is in model metres.
fn lip(p:vec3<f32>,width:f32,c:vec3<f32>)->vec4<f32> {
    let cat=u.custom[0].x==4.;
    let goat=u.custom[0].x==5.;
    let z=abs(p.z);
    let gate=select(select(.51,.515,cat),.589,goat);
    if p.x<gate {return vec4(c,0.);}
    var edge=.644 + .012*smoothstep(.047,.073,z) + .008*smoothstep(.601,.643,p.x);
    var nose=.698;
    var thickness=.0048;
    var ink=vec3(.006,.004,.007);
    if cat {
        edge=.53+.013*(1.-smoothstep(.0,.032,z))+.002*smoothstep(.033,.059,z);
        nose=.579;
        thickness=.00111;
        ink=vec3(.073,.02,.017);
    } else if goat {
        edge=.663+.008*(1.-smoothstep(.0,.043,z))+.0017*cos(z*131.);
        nose=.704;
        thickness=.00131;
        ink=vec3(.037,.014,.013);
    }
    let philtrum=max(z-.00094,max(edge-p.y,p.y-nose));
    let hairs=(.000117*sin(p.z*835.+p.y*73.)+.000136*sin(p.z*367.-p.x*179.))*
              (1.-smoothstep(.0011,.0034,width));
    let crack=min(philtrum,abs(p.y-edge+hairs)-thickness);
    let aa=clamp(width*.58,.00038,.0027);
    let end=smoothstep(gate,gate+.031,p.x);
    let fade=1.-smoothstep(-aa,aa,crack);
    let cushion=1.-smoothstep(.0,.006,crack);
    let cheek=1.-smoothstep(.021,.058,z)*select(.21,.982,cat || goat);
    let mouth=end*cheek;
    // Soften the shadow around the crease and roll a low ridge along
    // the lower lip. Both follow the skin as the jaw moves.
    let below=edge-p.y;
    let roll=1.-smoothstep(.0,.0062,abs(below-.0049));
    let plane=1.-smoothstep(.003,.016,abs(below-.0008));
    let lift=.00081*roll-.0021*cushion-.00063*fade;
    let shadow=(.091*plane+.141*roll)*mouth;
    let split=mix(c*(1.-shadow),ink,mouth*(.417*cushion+.505*fade));
    return vec4(split,mouth*lift*(1.-smoothstep(.002,.009,width)));
}

// A lock narrows toward the tip. Keep the broad strands parallel as
// the edges converge and taper only the fine streaks. Average each
// frequency away before it shimmers or aliases to a darker stripe.
fn lock_grain(uv:vec2<f32>,t:f32,width:f32)->f32 {
    let phase=uv.y;
    var value=.111*(phase-.5)-.026*(1.-t);
    if width<1.47 {
        let tuft=1.-smoothstep(.52,1.47,width);
        let lock=1.-smoothstep(.21,.615,width);
        let band=comb(vec2(uv.x*1.144+phase*17.+t*.502,t*.53+phase*28.));
        value+=.362*band*tuft*(1.-.51*lock);
        if lock>0. {
            let fibre=comb(vec2(uv.x*2.888+phase*23.+t*.233,t*.419+phase*41.));
            value+=.422*fibre*lock;
        }
    }
    let pixel=width/max(.018,1.01-t);
    if pixel<.71 {
        let across=uv.x/(1.01-t);
        let wisps=phase*71.+.37*t+.27*sin(t*3.4+phase*17.);
        let stripe=comb(vec2(across*3.7+wisps,t*1.38+phase*13.));
        value+=.233*stripe*(1.-smoothstep(.287,.71,pixel));
        if pixel<.31 {
            let fine=comb(vec2(across*9.37+wisps,t*.43+phase*11.));
            value+=.24*fine*(1.-smoothstep(.11,.31,pixel));
        }
    }
    return value;
}

var<private> lining:f32;
var<private> pigment:vec3<f32>;
var<private> fur:f32;
var<private> damp:f32;
var<private> fibre_height:f32;
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let part=round(s.uv.x);
    let around=(s.uv.x-part)*1.25;
    let lengthwise=s.uv.y;
    let width=fwidth(around);
    let along_pixel=fwidth(lengthwise);
    let distance=length(s.view_position);
    let p=vec3(s.uv1,s.uv2.x);
    let dx=dpdx(p);
    let dy=dpdy(p);
    let spread=max(length(dx),length(dy));
    let ribbon=length(vec2(dx.x,dy.x));
    let dither=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
    let focus=fract(u.custom[0].y*4.)>=.5;
    let fade=select(1.,.32,focus);
    if smoothstep(.26*fade,.65*fade,distance)<=dither {discard;}
    if part>=26. {
        pigment=trinket(s.uv,u.custom[0].y,base.r,width*2.);
        fibre_height=charm_relief;
        return vec4(pigment,base.a);
    }
    let coated=has_coat(i32(part),lengthwise);
    pigment=base.rgb;
    if coated {pigment=coat_pigment(i32(part),base.rgb,s,spread);}
    var mouth=0.;
    if part==2. && s.uv2.y<0. {
        let relief=lip(p,spread,pigment);
        pigment=relief.rgb;
        mouth=relief.a;
    }
    // Keep the warm ear lining visible under white and black markings.
    // The tufts along its rim still inherit the coat.
    if part==3. && s.uv2.y<0. {
        let cat=u.custom[0].x==4.;
        let goat=u.custom[0].x==5.;
        let a=(around+.5)*6.283185;
        let span=sin(a)*select(sign(p.z),1.,goat);
        let curl=cos(a);
        let t=lengthwise;
        let bowl=smoothstep(.365,.735,curl)*smoothstep(.127,.32,t)*(1.-smoothstep(.73,.963,t));
        let fold=span-.62*t+.51;
        let canal=length(vec2((span+.023)*.54,t-.346));
        let root=1.-smoothstep(.053,.296,canal);
        let ridge=(1.-smoothstep(.07,.18,abs(fold)))*(1.-smoothstep(.45,.68,t));
        let tone=select(select(vec3(.239,.085,.062),vec3(.472,.167,.122),cat),vec3(.329,.155,.097),goat);
        let thin=comb(vec2(span*.8+t*.56,t)*vec2(14.,3.));
        let skin=tone*(.56+.52*t+.077*thin+.23*ridge);
        let shadow=.42+.52*(1.-root);
        let cup=mix(skin*shadow,vec3(.025,.008,.007),root*.681);
        let rim=smoothstep(.18,.486,curl)*(1.-smoothstep(.568,.72,curl));
        pigment=mix(pigment*(1.+rim*.48),cup,bowl);
    }
    fur=0.;
    damp=0.;
    if coated {
        // Match the moisture on each strand to the skin at its root.
        // Shorter face hair dries first after leaving the water.
        let height=select(p.y,s.uv2.x,s.uv2.y>=0.);
        damp=coat_water(i32(part),height);
        let soak=smoothstep(.50,.94,damp);
        pigment*=1.-.622*damp-.168*soak;
        // Light scatters through neighbouring hairs. Preserve the deeper
        // shadows in a wet coat and under the short hair around the eyes.
        let long=part==0. || part==1. || part==7.;
        let tuft=s.uv2.y>=0.;
        let fill=select(select(.19,.48,tuft),select(.54,.66,tuft),long);
        var cover=0.;
        if distance<7.2 {
            cover=coat_occlusion(s,part)*(1.-smoothstep(3.8,7.2,distance));
            pigment*=1.-cover;
        }
        // Covered areas already have a stable contact shadow. Keep
        // screen-space occlusion from darkening each crossing hair again.
        scatter_fibres(min(.865,fill+.45*cover)*(1.-.37*damp),distance);
        if part==6. && !tuft {
            // The lining keeps its pigment and wet sheen through
            // coat changes. Blend into short fur across the rim.
            lining=smoothstep(-.22,.37,cos(around*6.283185))*
                   smoothstep(.46,.53,p.x)*smoothstep(.622,.638,p.y);
            pigment=mix(pigment,base.rgb*(1.-.58*cover),lining);
        }
    }
    if coated && distance<11. {
        if s.uv2.y>=0. {
            let t=s.uv2.y;
            fur=lock_grain(s.uv1,t,ribbon);
            if part==3. {
                pigment*=vec3(.76,.677,.62)+vec3(.174,.160,.145)*t;
            }
        } else {
            fur=grain(s,i32(part),p,spread);
        }
        if damp>.01 && s.uv2.y>=0. {
            let group=.283*(s.uv1.y-.5)-.13*(1.-s.uv2.y);
            fur+=damp*group*(1.-smoothstep(.68,1.61,ribbon));
        }
        fur*=(1.-smoothstep(7.,11.,distance))*(1.+.21*damp)*(1.-lining);
    }
    let nap=select(.00089,.00039,part==2.)*(1.-.28*damp);
    fibre_height=mouth+fur*select(nap,.00024,s.uv2.y>=0.);
    if lining>0. {
        // A slightly ridged wet lip turns in towards the tongue.
        // Keep the groove continuous across the mirrored sides.
        let arc=sin(around*6.283185);
        let q=vec2(p.x*98.,abs(arc)*5.);
        let ripples=comb(q)*(1.-smoothstep(.001,.009,spread));
        let rim=lining*(1.-smoothstep(.18,.67,cos(around*6.283185)));
        fibre_height+=lining*ripples*.00023+.00057*rim;
        pigment*=1.+lining*(.18*ripples-.13)+.22*rim;
    }
    if part>=14. && part<=17. && u.custom[0].x==5. {
        let bow=.068*cos(around*6.283+.89*lengthwise);
        let wall=vec2(around+.023*lengthwise,lengthwise+bow);
        let grain=comb(wall*vec2(79.,5.))*(1.-smoothstep(.003,.023,width));
        let growth=comb(wall*vec2(4.,21.))*(1.-smoothstep(.017,.09,along_pixel));
        let band=1.-smoothstep(.018,.067,abs(wall.y-.678));
        let wear=.57*grain+.41*growth+.18*band;
        fibre_height=wear*.0013;
        return vec4(pigment*(1.+.63*wear),base.a);
    }
    if part==18. {
        // The rings follow the raised bands in the mesh. Short fibres
        // running up the horn fray the boundary of each growth layer.
        let t=lengthwise;
        let a=(around+.5)*6.283185;
        let cut=comb(vec2(around*75.,7.*t));
        let stria=around+.014*sin(17.*t+3.*sin(a))+.002*cut;
        let grain=comb(vec2(179.*stria,t*8.))*(1.-smoothstep(.002,.015,width));
        let scale=14.7*t+.117*cos(19.*t)+(.54*sin(a)+.28*cos(3.*a))*.159155;
        let phase=scale+.046*grain+.089*cut;
        let ring=fract(phase+.51);
        let core=(1.-smoothstep(.031,.138,abs(ring-.298)));
        let ridge=(1.-smoothstep(.078,.27,abs(ring-.505)));
        let relief=(.32*ridge-.68*core)*(1.-smoothstep(.19,.91,t))*
                   (1.-smoothstep(.008,.029,along_pixel));
        let fleck=comb(vec2(around*19.,t*118.))*(1.-smoothstep(.004,.026,width));
        let wear=.54*grain+.39*fleck+.29*cut+relief;
        fibre_height=.00187*wear;
        return vec4(pigment*max(.13,1.+.64*wear),base.a);
    }
    if part==8. {
        pigment=band_color(pigment,around,lengthwise,width);
        return vec4(pigment,base.a);
    }
    if part==19. {
        pigment=enamel(pigment,around,lengthwise,spread);
        return vec4(pigment,base.a);
    }
    if part==9. || part==24. {
        let pits=comb(p.yz*710.+p.x*314.)*(1.-smoothstep(.00084,.0037,spread));
        let patina=comb(p.xy*78.-p.z*81.);
        fibre_height=pits*.00009;
        pigment*=1.+.25*pits+.28*patina;
        return vec4(pigment,base.a);
    }
    if part==20. {
        let grain=vec2(around*78.,lengthwise*106.);
        let taste=comb(grain)*(1.-smoothstep(.001,.003,spread));
        let ripple=comb(grain*vec2(.23,.15));
        let fold=(1.-smoothstep(.0006,.0036,abs(p.z+.0006*ripple)))*smoothstep(.001,.005,p.y-.655);
        fibre_height=taste*.00021+ripple*.00014-.0005*fold;
        pigment*=1.+.23*taste+.15*ripple-.287*fold;
        return vec4(pigment,base.a);
    }
    if part==5. && distance<4. {
        // Fine pores break up the wet reflection across the nose leather.
        let leather=comb(vec2(around*90., lengthwise*45.))*(1.-smoothstep(.006,.023,width));
        fibre_height=leather*.00017;
        return vec4(base.rgb*(1.+leather*.36),base.a);
    }
    if part==4. {
        pigment=eye_color(s,base.rgb,width,spread);
        return vec4(pigment,base.a);
    }
    return vec4(pigment*max(.28,.98+fur*select(.9,1.,s.uv2.y>=0.)),base.a);
}

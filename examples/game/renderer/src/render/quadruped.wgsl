// The same skin runs in the color pass and the dynamic shadow pass.
fn animal_turn(v:vec2<f32>, angle:f32)->vec2<f32> {
    let s=sin(angle);
    let c=cos(angle);
    return vec2(v.x*c-v.y*s, v.x*s+v.y*c);
}

// The shortest rotation from up to normalize(-grade.x,1,-grade.y).
// Use the same frame for a loaded paw and a resting brush.
fn on_slope(v:vec3<f32>,grade:vec2<f32>,c:f32)->vec3<f32>{
    let rise=dot(v.xz,grade);
    let xz=v.xz-grade*c*(v.y+c*rise/(1.+c));
    return vec3(xz.x,c*(v.y+rise),xz.y);
}

fn bone(p:vec2<f32>,a:vec2<f32>,b:vec2<f32>,start:vec2<f32>,end:vec2<f32>)->vec2<f32> {
    let rest=b-a;
    let axis=end-start;
    let along=dot(rest,p-a)/max(.000001,dot(rest,rest));
    let side=dot(vec2(-rest.y,rest.x),p-a)*inverseSqrt(max(.000001,dot(rest,rest)));
    return start+along*axis+vec2(-axis.y,axis.x)*side*inverseSqrt(max(.000001,dot(axis,axis)));
}

fn paw(p:vec3<f32>,joint:i32)->vec3<f32> {
    let i=(joint-10)%4;
    let a=4+2*i;
    let breed=i32(u.custom[0].x)-3;
    let r=breed*4+select(0,2,i>1);
    let upper=u.custom[a];
    let lower=u.custom[a+1];
    let hip=leg_bind[r];
    let heel=leg_bind[r+1];
    let stance=u.custom[12+i];
    let track=half_track[breed]*select(1.,-1.,i%2==1);
    let shift=stance.x-track;
    // Rotate the sole onto the support plane about its contact point.
    // See Pose::skin_rows. Flex in the tangent plane before tilting
    // the foot. Compression leaves the pad bottoms at height zero.
    let code=round(.5*stance.z);
    let grade=vec2(stance.y,stance.z-2.*code);
    var v=p.xz-vec2(heel.z,track);
    var height=p.y;
    if joint>=14 {
        let load=code/63.;
        if breed==2 {
            // The two rigid walls part slightly about the joined heel.
            let wall=clamp(v.y/.004,-1.,1.);
            let lever=max(0.,v.x+.021)*(1.-smoothstep(.032,.079,p.y));
            v.y+=(load-.46)*.043*lever*wall;
        } else {
            let pad=smoothstep(-.027,.046,v.x)*(1.-smoothstep(.039,.078,p.y));
            let flex=pad*(load-.57);
            v.y*=1.+flex*select(.124,.156,breed==1);
            v.x*=1.+flex*.052;
            height*=1.-flex*.162;
        }
    }
    let c=inverseSqrt(1.+dot(grade,grade));
    let sole=on_slope(vec3(v.x,height,v.y),grade,c);
    let toe=vec3(lower.z,lower.w-heel.w,stance.x)+sole;
    // Join the shin at the rotated pad centre, with the same weights
    // for the leg and for the separate pads, toes and nails.
    let pad=lower.zw-heel.w*vec2(grade.x*c,1.-c);
    let hinge=bone(p.xy,heel.xy,heel.zw,lower.xy,pad);
    let lateral=grade.y*c*heel.w*(1.-smoothstep(heel.w,heel.y,p.y));
    let blend=smoothstep(heel.w-.004,heel.w+.051,p.y);
    let roll=mix(toe,vec3(hinge,p.z+shift-lateral),blend);
    if joint>=14 { return roll; }
    let thigh=bone(p.xy,hip.xy,hip.zw,upper.xy,upper.zw);
    let shin=bone(p.xy,hip.zw,heel.xy,upper.zw,lower.xy);
    var q=mix(roll.xy,shin,smoothstep(heel.y-.025,heel.y+.026,p.y));
    q=mix(q,thigh,smoothstep(hip.w-.051,hip.w+.064,p.y));
    q=mix(q,p.xy+upper.xy-hip.xy,smoothstep(hip.y-.044,hip.y+.078,p.y));
    return vec3(q,mix(roll.z,p.z,smoothstep(heel.y-.04,hip.y,p.y)));
}

fn turn_brush(v:vec3<f32>,angles:vec2<f32>)->vec3<f32>{
    let xy=animal_turn(v.xy,angles.y);
    let xz=animal_turn(vec2(xy.x,v.z),angles.x);
    return vec3(xz.x,xy.y,xz.y);
}

fn fold_link(p:vec3<f32>, link:Fold, sit:f32, swim:f32, t:f32, flex:vec2<f32>)->vec3<f32>{
    let w=clamp(.5+(t-link.at.w)*link.span.w,0.,1.);
    if w==0. {return p;}
    // Round the corner over a quadratic arc. The pivot offset is zero
    // at each end of the blend, greatest halfway between the bones.
    let v=p-link.at.xyz+(1.-w)*link.span.xyz;
    var arc=v;
    if any(flex!=vec2(0.)) {arc=turn_brush(v,flex);}
    if sit>0. || swim>0. {
        let curl=select(link.turn,link.other,u.custom[3].y<0.);
        let q=normalize(vec4(0.,0.,0.,1.-sit-swim)+curl*sit+link.trail*swim);
        arc+=2.*cross(q.xyz,cross(q.xyz,arc)+q.w*arc);
    }
    return p+w*(arc-v);
}

// Match Back in the gait solver. Subtract the shear introduced by the
// two independent support heights. Rotate the rib cage as one piece,
// leaving shallow breathing and the seated curl on their original arcs.
fn back_shift(p:vec2<f32>,spine:f32)->vec2<f32>{
    let trunk=u.custom[1];
    let index=(i32(u.custom[0].x)-3)*4;
    let front=leg_bind[index].xy;
    let hip=leg_bind[index+2].xy;
    let rise=trunk.x-trunk.y;
    let tilt=smoothstep(.032,.13,abs(rise))*(1.-smoothstep(0.,.4,trunk.w));
    let s=clamp(rise/(front.x-hip.x),-.64,.64)*tilt;
    let c=sqrt(1.-s*s)-1.;
    let y=p.y-.5*(front.y+hip.y);
    // The upper leg takes the weight below the sternum. Avoid
    // swinging its near side across a planted limb on the far side.
    let shoulder=smoothstep(-.194,-.044,y);
    return vec2(shoulder*(c*p.x-s*y),c*y+s*(p.x-mix(hip.x,front.x,spine)));
}

fn carriage(packed:f32)->vec3<f32>{
    let bits=bitcast<u32>(abs(packed))-0x20000000u;
    return vec3<f32>(vec3(bits,bits>>10u,bits>>20u)&vec3(1023u))/512.-1.;
}

// Let long guard hairs bend sideways as they touch the ground.
// A smooth contact keeps the lighting continuous across the fold.
// Bound the deflection where the ground falls away beyond the feet.
fn settle_coat(p:vec3<f32>,grade:vec2<f32>,slide:vec2<f32>,limit:f32)->vec3<f32>{
    let d=dot(grade,p.xz)+.0015-p.y;
    let press=min(limit,(d+sqrt(d*d+.000084))*.5);
    return p+press*vec3(slide.x,1.+dot(grade,slide),slide.y);
}

fn brush(p:vec3<f32>, t:f32)->vec3<f32>{
    let kind=u.custom[0].x;
    let trunk=u.custom[1];
    let tail=u.custom[3];
    let cat=kind==4.;
    let hinge=select(select(dog_fold[0].at.xyz,cat_fold[0].at.xyz,cat),
                     vec3(-.345,.577,0.),kind==5.);
    // Match Swing::packed. The first angle acts at the hip. The
    // second is relative to the moving frame of the middle link.
    let code=i32(tail.x);
    let yaw=vec2<f32>(vec2(code&4095,code>>12u))/2048.-1.;
    let slopes=carriage(tail.y);
    let dog=max(smoothstep(.035,.42,-slopes.y),smoothstep(.25,1.,trunk.w));
    let weight=select(dog,smoothstep(0.,.32,trunk.w),cat);
    let grade=slopes.yz*select(weight,0.,kind==5.);
    let pitch=slopes.x*select(dog_fold_pitch,cat_fold_pitch,cat);
    let flex=vec2(yaw.y,pitch.y);
    let swim=max(0.,floor(trunk.z))/1024.;
    var q=p;
    // A standing animal bends just one link. During a fold, work
    // from the tip to the root so each parent carries its children.
    if trunk.w>0. || swim>0. {
        if cat {
            for(var i=cat_fold_last;i>=0;i--){
                q=fold_link(q,cat_fold[i],trunk.w,swim,t,select(vec2(0.),flex,i==cat_fold_hinge));
            }
        } else if kind==3. {
            for(var i=dog_fold_last;i>=0;i--){
                q=fold_link(q,dog_fold[i],trunk.w,swim,t,select(vec2(0.),flex,i==dog_fold_hinge));
            }
        }
    } else if cat {
        q=fold_link(q,cat_fold[cat_fold_hinge],0.,0.,t,flex);
    } else if kind==3. {
        q=fold_link(q,dog_fold[dog_fold_hinge],0.,0.,t,flex);
    }
    let v=turn_brush(q-hinge,vec2(yaw.x,select(pitch.x,slopes.x,kind==5.)));
    let c=inverseSqrt(1.+dot(grade,grade));
    q=hinge+on_slope(v,grade,c);
    let shift=vec2(.107*trunk.w,trunk.y+fract(trunk.z)*smoothstep(0.,.46,t));
    q+=vec3(shift+back_shift(hinge.xy,0.),0.);
    if kind!=5. && swim<.35 {
        let run=smoothstep(.34,.91,t);
        let slide=select(vec2(.58*run-.41,.63),vec2(.57,.28-.65*run),cat);
        let along=slide*vec2(1.,select(1.,-1.,tail.y<0.));
        let pressed=settle_coat(q,slopes.yz,along,select(.118,.074,cat));
        q=mix(pressed,q,smoothstep(0.,.35,swim));
    }
    return q;
}

// Spread part of a long glance down the neck. The band follows
// locally. Rigid metal fittings use one weight at the attachment.
fn neck_turn(p:vec3<f32>,neck:vec2<f32>,angle:f32,weight:f32)->vec3<f32>{
    if angle==0. {return p;}
    let d=animal_turn(vec2(p.x-neck.x,p.z),angle*weight);
    return vec3(neck.x+d.x,p.y,d.y);
}

fn neck_twist(yaw:f32)->f32 {
    return .36*sign(yaw)*max(0.,abs(yaw)-.43);
}
fn neck_rise(neck:vec2<f32>)->vec3<f32> {
    let trunk=u.custom[1];
    return vec3(back_shift(neck,1.)+vec2(-.055*trunk.w,trunk.x),0.);
}

fn on_neck(p:vec3<f32>,neck:vec2<f32>,twist:f32,weight:f32)->vec3<f32> {
    let xy=neck+animal_turn(p.xy-neck,u.custom[2].x*weight);
    return neck_turn(vec3(xy,p.z),neck,twist,weight);
}

fn turn_head(p:vec3<f32>,skull:vec2<f32>,twist:f32)->vec3<f32> {
    let info=u.custom[0];
    let nod=u.custom[2];
    var q=p;
    // The dog cocks its head on a high, sideways glance. Rotate
    // the entire skull so the ears, tongue and eyes follow it.
    let bank=select(.87,.49*smoothstep(-1.01,-.34,nod.x),info.x==5.);
    let look=.17*sign(nod.z)*smoothstep(.43,.90,abs(nod.z))*smoothstep(.055,.31,nod.y);
    let tilt=select(0.,look,info.x==3.)-bank*u.custom[14].w;
    let side=animal_turn(vec2(q.y-skull.y,q.z),tilt);
    q=vec3(q.x,skull.y+side.x,side.y);
    let cheek=skull.xy+animal_turn(q.xy-skull,nod.y);
    q=vec3(cheek,q.z);
    let gaze=vec2(skull.x,0.)+animal_turn(vec2(q.x-skull.x,q.z),nod.z-twist);
    return vec3(gaze.x,q.y,gaze.y);
}

// Only the tack sewn to the band deforms with the neck. Swing
// the metal as a rigid piece beneath its ring, even when grazing.
fn pendant_pose(p:vec3<f32>,neck:vec2<f32>,skull:vec2<f32>,twist:f32)->vec3<f32> {
    let info=u.custom[0];
    let trunk=u.custom[1];
    let nod=u.custom[2];
    let hinge=tag_hinge[i32(info.x)-3].xy;
    let scarf=smoothstep(neck.y-.046,skull.y-.031,hinge.y);
    let anchor=neck+animal_turn(hinge-neck,nod.x*scarf);
    let stir=sin(info.z*4.61)*.074+u.custom[15].w*.061;
    let rock=clamp(2.5*u.custom[14].w+stir,-.53,.53);
    let swing=clamp((trunk.x-trunk.y)*.63+.056*sin(info.z*6.16)+.13*abs(info.w),-.19,.46);
    let xy=animal_turn(p.xy-hinge,swing);
    let yz=animal_turn(vec2(xy.y,p.z),rock);
    return neck_turn(vec3(anchor.x+xy.x,anchor.y+yz.x,yz.y),neck,twist,scarf);
}

// Close the upper lip against the jaw. A pore and the full length
// of its whisker must follow the same point on the skin.
fn lip_offset(p:vec3<f32>,jaw:f32)->vec3<f32> {
    let seal=1.-smoothstep(.027,.102,jaw);
    let lip=(1.-smoothstep(.651,.684,p.y))*smoothstep(.486,.58,p.x);
    return vec3(0.,-lip*(.005+.009*seal),p.z*.118*lip*seal);
}

fn pose_point(p:vec3<f32>, uv:vec2<f32>)->vec3<f32> {
    let joint=i32(round(uv.x));
    if joint>=10 && joint<=17 {return paw(p,joint);}
    let info=u.custom[0];
    let trunk=u.custom[1];
    let nod=u.custom[2];
    let twist=neck_twist(nod.z);
    let tail=u.custom[3];
    let cat=info.x==4.;
    let pivots=head_bind[i32(info.x)-3];
    let neck=pivots.xy;
    let raised_neck=neck_rise(neck);
    let skull=pivots.zw;
    // Rotate the whole clasp by the neck weight at its pin. Bending
    // each edge separately would squash the stone when the goat grazes.
    if joint>=26 {
        if !charm_shown(joint,info.y) {return vec3(0.);}
        let height=tag_hinge[i32(info.x)-3].z;
        let weight=smoothstep(neck.y-.046,skull.y-.031,height);
        return on_neck(p,neck,twist,weight)+raised_neck;
    }
    if joint==19 || joint==24 {
        return pendant_pose(p,neck,skull,twist)+raised_neck;
    }
    let breath=.014*sin(info.z*select(2.91,3.7,cat));
    let spine=smoothstep(-.255,.222,p.x);
    let rise=mix(trunk.y,trunk.x,spine);
    var q=p;
    if joint==0 {
        // Roll the shoulders about the line of the back. A shear
        // pulled the far flank into a ridge during a vigorous shake.
        let center=select(select(.50,.426,cat),.564,info.x==5.);
        let h=p.y-center;
        let lean=u.custom[14].w*smoothstep(-.24,-.09,h)*(.47+.53*spine);
        let c=sqrt(1.-lean*lean);
        q.z=(p.z*c-h*lean)*(1.+breath);
        q+=vec3(back_shift(p.xy,spine),0.);
        q.y+=rise+p.z*lean+h*(c-1.);
        q.x+=mix(.107,-.055,spine)*trunk.w;
        // Round the back between the supported pelvis and the shoulders
        // as the haunches tuck. The tabby arches further up the spine.
        let flex=trunk.w*smoothstep(-.384,-.127,p.x)*(1.-smoothstep(-.032,.232,p.x));
        let back=flex*smoothstep(-.009,.154,p.y-select(.43,.334,cat));
        q.x-=select(.064,.102,cat)*back;
        q.y+=select(.034,.041,cat)*back;
        // The continuous torso carries two independent weights. The
        // remaining weight stays on the spine as the shoulders glide.
        let scarf=smoothstep(neck.y-.046,skull.y-.031,p.y);
        let nape=on_neck(p,neck,twist,scarf)+raised_neck;
        // See limb_binding. Use the same bone for the full lock of fur.
        let limb=10+i32(bitcast<u32>(uv.x)&3u);
        let leg=uv.x*2.5;
        q=q*(1.-leg-uv.y)+nape*uv.y+paw(p,limb)*leg;
        if trunk.w>.2 && p.x<0. && p.y<.54 {
            let slide=vec2(-.46,.39*clamp(24.*p.z,-1.,1.));
            let pressed=settle_coat(q,carriage(tail.y).yz,slide,.034);
            let seat=smoothstep(.2,.9,trunk.w)*smoothstep(0.,.12,-p.x);
            let band=smoothstep(.069,.154,p.y)*(1.-smoothstep(.43,.54,p.y));
            q=mix(q,pressed,seat*band);
        }
    } else if joint==7 {
        q=brush(p,uv.y);
    } else {
        if joint==4 {
            // A closed lid rests against the globe. Keep its corners
            // anchored to the canthi and round the contact surface.
            let ab=vec2((uv.x-4.)*2.5,uv.y*2.-1.);
            let arch=max(0.,1.-ab.x*ab.x);
            let roll=nod.w*arch*(1.-ab.y*ab.y);
            let axis=eye_axis[i32(info.x)-3];
            q-=axis*vec3(1.,1.,sign(p.z))*(lid_travel*roll);
        }
        if joint==5 && info.x==3. && (trunk.w>0. || trunk.z<0.) {
            // Four short inhalations near the middle of the quiet
            // pause. Expand the soft rim, leaving the bridge anchored.
            let phase=info.z*pause_rate;
            let breath=.5-.5*cos(phase*32.);
            let rest=trunk.w*(1.-smoothstep(.011,.046,tail.z));
            let touch=max(0.,-floor(trunk.z))/1024.;
            let inhale=touch*(1.-smoothstep(.007,.08,tail.z));
            let sniff=rest*smoothstep(.879,.986,cos(phase))*breath+inhale;
            let wing=vec2(p.y-.706,abs(p.z)-.023);
            let lip=(1.-smoothstep(.009,.024,length(wing)))*smoothstep(.639,.65,p.x);
            let flare=wing*.143+vec2(.00056,.00038);
            q+=sniff*lip*vec3(.00047,flare.x,sign(p.z)*flare.y);
        }
        if joint==21 {
            // Pivot the entire curved whisker. The encoded root is
            // shared by every ring, so even a fast turn preserves arc length.
            let root=vec3(floor(uv.y)/4096.,fract(uv.y),uv.x-21.);
            if info.z>0. {
                let side=sign(root.z);
                let arm=p-root;
                let eyes=u.custom[12].w;
                let roll=u.custom[14].w;
                let wet=max(0.,floor(trunk.z))/1024.;
                let lag=side*(.29*roll-.017*u.custom[15].w);
                let strike=select(abs(info.w),max(info.w,tail.z/.14),cat);
                let face=select(.163,.532,cat)*strike+.109*abs(eyes);
                let lead=face+lag-.29*wet;
                let tilt=.105*strike-.176*wet+.118*roll*side;
                let sweep=animal_turn(arm.xz,-side*lead);
                let rise=animal_turn(vec2(arm.y,sweep.y),-side*tilt);
                q=root+vec3(sweep.x,rise);
            }
            if !cat {q+=lip_offset(root,tail.z);}
        }
        let mandible=joint==2 && info.x!=3. && uv.y>0.;
        let lower_jaw=joint==6 || joint==25;
        if joint==1 || lower_jaw || joint==20 || mandible {
            if joint==1 {
                // Keep the long hair hanging down under a lowered muzzle.
                let chin=vec2(.565,.646);
                let drop=smoothstep(.0,.076,chin.y-p.y);
                let swing=.05*sin(info.z*4.15)+.04*sin(info.z*2.28);
                let gravity=drop*(tail.z-nod.x-nod.y+swing);
                let beard=chin+animal_turn(q.xy-chin,gravity);
                q=vec3(beard,q.z+drop*(.002*u.custom[15].w+.005*sin(2.8*info.z)));
            }
            let seal=1.-smoothstep(.014,.088,tail.z);
            if joint==20 && info.x==3. {
                let tip=smoothstep(.29,.98,uv.y);
                let close=1.-smoothstep(.052,.105,tail.z);
                // Both the bark and the bite retract the tongue. Let
                // running pant harder without accidentally triggering either.
                let tuck=max(close,abs(info.w));
                // Slide along the floor of the mouth. Bend a quarter
                // circle over the lip and continue down its tangent.
                let pant=sin(info.z*9.6-1.7*tip);
                let wag=sin(info.z*3.3)-.71*u.custom[15].w;
                let reach=(p.x-.512)/.182;
                let x=p.x+reach*(mix(-.011,.003,smoothstep(.08,.22,tail.z))+.0042*pant-.104*tuck);
                let extra=x-.625;
                let bend=clamp(extra/.024,0.,1.52);
                let tangent=extra-.024*bend;
                let y=p.y-.007+.020*seal;
                let arc=animal_turn(vec2(tangent,y-.626),-bend);
                let side=p.z*(1.-.13*tuck)+smoothstep(-.014,.06,extra)*(.005*wag-.004);
                q=vec3(.625+arc.x,.626+arc.y,side);
            }
            if lower_jaw && info.x==3. {
                let lip=smoothstep(.482,.63,p.x)*seal;
                q.y+=.025*lip;
                q.x-=.009*lip;
            }
            let hinge=skull+vec2(.071,-.061);
            // Keep the corner of the lip attached to the cheek as
            // the chin drops. The teeth follow the bone throughout.
            let fold=(1.-smoothstep(.469,.548,p.x))*smoothstep(.608,.655,p.y);
            let weight=select(1.,1.-fold,joint==6);
            // The goat's folded lining shares its lips' two jaw weights.
            let lining=joint==20 && info.x==5.;
            let jaw=tail.z*select(weight,uv.y,mandible || lining);
            q=vec3(hinge+animal_turn(q.xy-hinge,-jaw),q.z);
        }
        if joint==3 {
            let side=sign(p.z);
            let goat=info.x==5.;
            let anchor=select(select(vec3(.375,.786,.079),vec3(.353,.663,.078),cat),vec3(.399,.83,.066),goat);
            let base=anchor*vec3(1.,1.,side);
            let folded=smoothstep(.0,.48,uv.y);
            let pulse=sin(info.z*16.+side*.9)*smoothstep(.785,1.,cos(info.z*1.96+side*1.39));
            let alert=nod.z*.24+u.custom[12].w*.36;
            let twitch=(.26*pulse+.061*sin(info.z*2.71+side))*side;
            let pinned=abs(info.w)*.25+smoothstep(.16,.31,tail.z)*.21;
            // The nearer ear lays back before the hand passes it. A
            // goat turns its ear behind the cheek and lifts the tip.
            let touch=max(0.,-floor(trunk.z))/1024.;
            let near=touch*smoothstep(-.15,.15,side*nod.z);
            let tuck=folded*(.21*touch+.79*near);
            let yaw=folded*(twitch-alert+side*pinned)+side*tuck*select(.12,.71,goat);
            let pitch=folded*(.17*pulse-.26*pinned+.052*side*nod.z);
            let d=q-base;
            let twist=animal_turn(d.xz,yaw);
            // The ear tips follow the roll of the skull a little late.
            let trail=folded*select(.72,1.12,goat)*u.custom[14].w;
            let tip=animal_turn(vec2(d.y,twist.y),(pitch-.21*tuck)*side+trail);
            let water=max(0.,floor(trunk.z))/1024.;
            let back=select(select(.36,.405,cat),.143,goat);
            let fold=tuck*select(.92,.06,goat);
            q=base+vec3(animal_turn(vec2(twist.x,tip.x),water*back*folded+fold),tip.y);
        }
        if (joint==2 || joint==22) && info.x==3. {
            q+=lip_offset(p,tail.z);
        }
        let strap=joint==8 || joint==9;
        let scarf=smoothstep(neck.y-.046,skull.y-.031,p.y);
        let weight=select(1.,scarf,strap);
        if !strap {q=turn_head(q,skull,twist);}
        let raised=on_neck(q,neck,twist,weight);
        if joint==2 {
            // Keep the fur behind the jaw on the neck as the head turns.
            // Above the ear base the whole head still turns as a unit.
            let back=1.-smoothstep(-.036,.097,p.x-skull.x);
            let under=1.-smoothstep(-.081,.019,p.y-skull.y);
            q=mix(raised,on_neck(p,neck,twist,scarf),.77*back*under);
        } else {
            q=raised;
        }
        q+=raised_neck;
        if joint==1 && nod.x<-.96 {
            // The grazing goat has all four hooves down. Continue the
            // slope under its chin and sweep the tips back as they meet it.
            let front=(u.custom[5].w+u.custom[7].w)*.5-.054;
            let back=(u.custom[9].w+u.custom[11].w)*.5-.054;
            let ground=front+(front-back)*clamp((q.x-.255)/.558,0.,.68);
            let clearance=q.y-ground-.014;
            let fold=.5*(sqrt(clearance*clearance+.00066)-clearance);
            q=vec3(q.x-.81*fold,q.y+fold,q.z+sign(q.z)*.08*fold);
        }
    }
    return q;
}

// The brush trails at the waterline even when its rest pose is upright.
// Use the body scale of each species for the soaked band on the chest.
fn coat_water(part:i32, height:f32)->f32{
    // The damp band on a wader recedes from its belly to its toes.
    let state=u.custom[3].w;
    let wet=fract(state)*2.;
    if state<2. && wet<.001 {return wet;}
    let depth=floor(state*.5)/256.;
    let wade=smoothstep(.0,.071,depth)*(1.-smoothstep(depth-.009,depth+.077,height));
    if part==7 {return max(wet,wade);}
    let animal=u.custom[0].x;
    let line=select(select(.491,.418,animal==4.),.517,animal==5.);
    let above=smoothstep(line-.002,line+.224,height);
    return max(wade,wet*(1.-.49*above));
}
// Saturated guard hairs settle on the body and converge along the
// growth lines. This runs before the joints move, including in shadows.
fn damp_tip(p:vec3<f32>,n:vec3<f32>,size:f32,part:i32,wet:f32)->vec3<f32>{
    let long=part==0 || part==7;
    let mane=select(select(.09,.15,part==2),.269,long);
    let crown=smoothstep(.21,.83,abs(n.y));
    let side=vec3(.72,.65,-.25*sign(p.z));
    let tuft=mix(side,vec3(.135,.16,.974),crown);
    let seed=dot(p,tuft);
    let gather=sin(273.*seed+2.1*sin(35.*p.y-17.*p.x));
    let pull=min(.00458,size*.174)*gather;
    let down=vec3(0.,-.219*size,0.)-tuft*pull;
    let slip=down-dot(down,n)*n;
    let tilt=slip*select(.54,1.,long)-n*(mane*size);
    return p+wet*tilt;
}

// Both shadow and color receive the strand length in bind space.
fn coat_point(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>, units:f32, shell:bool)->vec3<f32>{
    let info=u.custom[0];
    let coat=i32(fract(info.y)*4.);
    let cat=info.x==4.;
    let dog=info.x==3.;
    let part=i32(round(uv.x));
    let plush=(cat && coat==1) || (dog && coat==2) || (info.x==5. && coat==1);
    let damp=coat_water(part,p.y);
    if shell {
        // The distant surface follows the average depth of the coat.
        // A loose lock can swing through its neighbour. The skin cannot.
        let depth=.0001*(units-1.);
        let winter=select(select(.72,1.12,cat),select(1.45,.79,cat),part==7);
        // Keep the tight folds of the leg and the collar clear.
        let trim=select(1.,1.-1.86*uv.x-.56*uv.y,part==0);
        let extra=select(0.,min(.014,depth*winter*trim),plush);
        let down=select(select(.27,.43,part==7),1.43,part==0);
        let fall=vec3(-.21,-down,0.)+n*select(.75,1.,part==7);
        return p+n*depth*(1.-.65*damp)+fall*extra*(1.-.91*damp);
    }
    let size=.001*units;
    var tip=p;
    if damp>.001 {tip=damp_tip(p,n,size,part,damp);}
    if !plush {return tip;}
    let strength=select(select(.64,1.19,cat),.69,dog);
    let side=sign(p.z);
    let clump=sin(p.z*97.+p.x*59.+p.y*21.);
    let twist=sin(p.z*182.+p.x*35.-p.y*32.);
    let sweep=sin(p.x*32.-p.z*76.+p.y*15.3);
    let swing=sin(info.z*2.3+11.*p.z+7.*p.x);
    var span=size*strength*(.97+.082*clump+.108*sweep);
    var fall=vec3(0.);
    let loft=1.-.74*damp;
    if part==0 {
        let chest=smoothstep(.062,.355,p.x-.31*abs(p.z));
        let shin=smoothstep(.069,.27,p.y);
        let cloak=smoothstep(.115,.337,p.y);
        let down=mix(.79,.94,chest);
        let neck=select(select(.658,.49,cat),.586,dog);
        let band=smoothstep(neck-.067,neck+.011,p.y+.13*(p.x-.32))*smoothstep(.155,.28,p.x);
        let falloff=mix(.903,1.02,chest);
        span*=mix(.323,falloff,shin)*(1.-.91*band);
        let top=smoothstep(.09,.88,n.y);
        let back=mix(-.56,-.202,chest);
        let out=.27*loft+.085*clump;
        let lean=mix(.058*sweep,.24*sweep+.077*twist,chest);
        let tangent=vec3(back+.142*twist,-down,lean+.067*swing-.193*side);
        let side_fall=mix(n*2.1-vec3(.28,.74,0.),tangent+n*out,cloak);
        fall=mix(side_fall,vec3(-.79,.138+.072*sweep,.16*side),top);
    } else if part==2 {
        let cheek=1.-smoothstep(.401,.49,p.x);
        span*=.12+.61*cheek;
        let crown=smoothstep(.587,.741,p.y);
        let back=vec3(-.44,-.77+.09*twist,side*.148+.156*clump)+.13*n;
        fall=mix(back,vec3(-.73,.019,side*.21),crown);
    } else if part==7 {
        let arc=uv.y;
        fall=vec3(-.196,-.32,side*.09)+select(1.,.43,cat)*loft*n;
        span*=(1.-smoothstep(.64,.9,arc)*.71);
    } else if part==3 {
        fall=vec3(.12,.71,side*.16)+.36*n;
        span*=.41;
    }
    return tip+span*fall*(1.-.52*damp);
}

// Only the color pipeline reads these to pose the surface normal.
var<private> bind_point:vec3<f32>;
var<private> posed_point:vec3<f32>;
var<private> joint_uv:vec2<f32>;

fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32> {
    bind_point=p;
    joint_uv=uv;
    // Tufts use negative lengths in millimetres. On the distant mesh
    // a second positive interval packs the depth of the same coat.
    let shell=uv.y>=2. && uv.x<7.5;
    if uv.y<0. || shell {
        let encoded=abs(uv.y)*.5;
        joint_uv.y=2.*fract(encoded);
        bind_point=coat_point(p,n,joint_uv,floor(encoded),shell);
    }
    // Carry the silver tail's dense undercoat and its guard hairs
    // together. Wet fur lies closer, as does the curl under a seated cat.
    if round(uv.x)==7. && u.custom[0].x==4. && i32(fract(u.custom[0].y)*4.)==1 {
        let wet=coat_water(7,p.y);
        let t=joint_uv.y;
        let plume=smoothstep(.02,.27,t)*(1.-smoothstep(.67,1.,t));
        bind_point+=n*.015*plume*(1.-.66*wet)*(1.-.52*u.custom[1].w);
    }
    posed_point=pose_point(bind_point,joint_uv);
    return posed_point;
}

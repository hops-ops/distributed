// Stop the wrist on the upstroke, then let it sweep past the elbow.
// Model-space pivots keep the vanes joined at every angle.
fn turn_feather(p:vec2<f32>, a:f32)->vec2<f32> {
    let c=cos(a);
    let s=sin(a);
    return vec2(c*p.x-s*p.y,s*p.x+c*p.y);
}
// Square distance from the coverts to the middle of the leather.
// Both sides of the Y follow the keel. The owl carries more down.
fn to_strap(p:vec3<f32>,a:vec3<f32>,b:vec3<f32>)->f32 {
    let d=b-a;
    let v=p-a;
    let off=v-d*saturate(dot(v,d)/dot(d,d));
    return dot(off,off);
}
fn harness_pressure(p:vec3<f32>,owl:bool)->f32 {
    if p.x<.103 || p.y>.035 {return 0.;}
    let side=vec2(p.y,abs(p.z));
    let down=select(0.,.011,owl);
    let q=vec3(p.x,side-down*normalize(side-vec2(.036,0.)));
    let a=vec3(.176,-.085,.009);
    let b=vec3(.19,-.057,.04);
    let c=vec3(.189,-.029,.073);
    let d=vec3(.165,-.01,.098);
    let e=vec3(.132,.008,.111);
    let lane=min(min(to_strap(q,a,b),to_strap(q,b,c)),min(to_strap(q,c,d),to_strap(q,d,e)));
    let disc=q-vec3(.176,-.086,0.);
    let bezel=1.-smoothstep(.00083,.00193,dot(disc,disc));
    return max(bezel,1.-smoothstep(.000084,.000534,lane));
}
// Bow along the bill before yawing the head toward the keeper.
fn turn_head(v:vec3<f32>,nod:vec2<f32>,yaw:f32,level:f32)->vec3<f32>{
    let cant=turn_feather(v.yz,nod.y);
    let pitch=turn_feather(vec2(v.x,cant.x),-nod.x);
    let face=turn_feather(vec2(pitch.x,cant.y),yaw);
    return vec3(turn_feather(vec2(face.x,pitch.y),level),face.y);
}
var<private> feather_normal:vec3<f32>;

// An ellipsoid fitted to the keel or the skull. Divide its implicit
// equation by the gradient length for distance in metres near the skin.
struct PlumageShell { normal:vec3<f32>, gap:f32 }
fn plumage_shell(point:vec3<f32>,radii:vec3<f32>,axes:mat3x3<f32>)->PlumageShell {
    let slope=point/(radii*radii);
    let factor=inverseSqrt(max(.00001,dot(slope,slope)));
    return PlumageShell(axes*(slope*factor),.5*(dot(point,slope)-1.)*factor);
}

// The breast follows some of the reach of a bow. At the join both
// layers lift towards a common tangent, so a swivel doesn't leave
// a ball-shaped rim above the shoulders. Leave the wings, harness,
// eye sockets, bill and the bristles over the nostrils alone.
fn neck_plumage(pos:vec3<f32>,cap:bool,tip:f32,reach:vec3<f32>,level:f32)->vec3<f32> {
    let breast=mat3x3(vec3(.765,.644,0.),vec3(-.644,.765,0.),vec3(0.,0.,1.));
    let keel=transpose(breast)*(pos+vec3(.029,.083,0.));
    if keel.x<=.175 {return pos;}
    let lift=.58*reach*smoothstep(.207,.322,keel.x);
    var q=pos+select(lift,vec3(0.),cap);
    let nod=u.custom[6].xy;
    let yaw=u.custom[1].w;
    let dx=turn_head(vec3(.978,.209,0.),nod,yaw,level);
    let dy=turn_head(vec3(-.209,.978,0.),nod,yaw,level);
    let skull=mat3x3(dx,dy,cross(dx,dy));
    let head=transpose(skull)*(q-vec3(.214,.114,0.)-reach)+vec3(.005,.003,0.);
    let owl=u.custom[3].y>.5;
    let eye=select(vec3(.066,-.002,.060),vec3(.117,-.011,.046),owl);
    let socket=length(vec3(head.xy,abs(head.z))-eye);
    let chin=head.x+select(.21,.59,owl)*head.y-.14*abs(head.z);
    let cheek=smoothstep(.034,.055,socket)*(1.-smoothstep(.034,.072,chin));
    let fade=cheek*smoothstep(.175,.249,keel.x);
    if fade<=0. {return q;}
    let back=keel-select(vec3(0.),transpose(breast)*lift,cap);
    let mantle=plumage_shell(back,select(vec3(.347,.149,.138),vec3(.353,.159,.152),owl),breast);
    let ruff=plumage_shell(head,select(vec3(.120,.080,.081),vec3(.145,.107,.128),owl),skull);
    let radius=select(.043,.056,owl);
    let t=clamp(1.-select(ruff.gap,mantle.gap,cap)/radius,0.,1.22);
    if t<=0. {return q;}
    let loft=.31*radius*t*t*fade;
    q+=select(mantle.normal,ruff.normal,cap)*loft;
    // Sweep the loose ends back over the coverts, keeping roots seated.
    let sweep=1.-smoothstep(-.018,.064,head.x);
    q+=.006*(ruff.normal-.96*mantle.normal)*(tip*tip*fade*smoothstep(0.,1.,t)*sweep);
    let plane=normalize(ruff.normal+mantle.normal+vec3(.0001));
    let axis=select(-plane,plane,dot(feather_normal,plane)>0.);
    feather_normal=mix(feather_normal,axis,.82*fade*saturate(t));
    return q;
}

fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32> {
    let joint=i32(round(uv.x));
    let wing=u.custom[0];
    let body=u.custom[1];
    let motion=u.custom[6];
    let level=-u.custom[3].x*.78-.09;
    let bow=turn_head(vec3(motion.zw,0.),vec2(0.),body.w,level);
    var q=p;
    feather_normal=n;
    if joint==12 && uv.y>=6. {
        // Stretch the inside of the bolster back over the deltoid.
        // Leave the pad and the contact patch beneath the toes rigid.
        let reach=u.custom[0].x;
        let span=saturate((.011-p.z)/.089);
        q.z-=reach*span;
        // A shallow lining over cloth and a deeper one over armor.
        // Scale about the crown so leather still meets the saddle.
        let thickness=u.custom[0].y;
        q.y+=(thickness-1.)*(p.y+.010+6.7*p.x*p.x);
        feather_normal.y/=thickness;
        feather_normal.x-=(thickness-1.)*13.4*p.x*feather_normal.y;
        feather_normal.z/=1.+select(0.,reach/.089,span>0.);
        return q;
    }
    if joint>=26 {
        return select(vec3(0.),p,charm_shown(joint,u.custom[3].w));
    }
    if joint==1 || joint>=14 {
        let side=sign(p.z);
        let span=abs(p.z);
        let wrist=vec2(.404,.083);
        let elbow=vec2(.06,.072);
        let bend=smoothstep(.285,.525,span);
        var tip=vec2(span,p.y);
        tip=turn_feather(tip-wrist,wing.y*bend)+wrist;
        tip=turn_feather(tip-elbow,wing.x)+elbow;
        let spread=turn_feather(vec2(tip.x-.28,p.x),-wing.z*bend);
        q=vec3(spread.y,tip.y+(p.x-.03)*wing.w*bend,(spread.x+.28)*side);
        // Elbow back, wrist forward. The forearm coverts line up
        // over the secondaries, then the primaries sweep back to
        // overlap beside the tail. Keep the upper surface outwards.
        let sweep=max(u.custom[4].w,smoothstep(.18,.974,u.custom[3].z));
        // The whole blade has a dorsal and a ventral side. Use the
        // wing plane for pigment so a rolled edge can't show a row of
        // dark pixels through the pale lining. Light still catches the
        // curvature of the actual vane after deformation.
        if joint==1 || joint>=16 {
            let plane=turn_feather(vec2(0.,1.),wing.x+wing.y*bend);
            let axis=turn_feather(vec2(plane.x,-wing.w*bend*plane.y),-wing.z*bend);
            let outwards=vec3(.038,.18,side);
            feather_normal=mix(vec3(axis.y,plane.y,axis.x*side),outwards,sweep);
        }
        let behind=.146-p.x;
        let cover=span+.46*behind;
        let slope=.077+.079*smoothstep(.058,.35,span);
        let shell=.017+.092*smoothstep(.061,.24,cover)+.49*(p.y-.044);
        var tuck=vec3(-.074+.479*span-.854*behind,
                      slope-.278*span-.178*behind,
                      side*(shell-.039*smoothstep(.27,.46,behind)));
        if joint>=16 {
            let finger=f32(joint-16)/9.;
            let t=uv.y;
            let across=side*(uv.x-f32(joint))*2.5;
            // The exposed outer fingers yield under pressure and
            // recover as the wrist reverses. Keep the vane roots fixed.
            let length=select(1.,.67,u.custom[3].y>.5);
            let outer=1.-smoothstep(.25,.83,finger);
            let pressure=.061*wing.w+.011*(wing.x-.14);
            let bend_tip=t*t*t*outer*pressure*length;
            q+=bend_tip*feather_normal*(1.+.23*across);
            let reach=select(.455,.385,u.custom[3].y>.5)-
                .175*abs(finger-.29)-.071*(1.-smoothstep(.0,.22,finger));
            let end=vec3(-reach,-.049+.092*finger,.037+.034*finger);
            let start=vec3(.084-.147*finger,.035-.104*finger,.107);
            let width=.026*(.31+.69*smoothstep(0.,.46,t))*(1.-.56*smoothstep(.9,1.,t));
            let root=mix(start,end,t-.031*across*across*smoothstep(.883,1.,t));
            let roof=.018*sin(3.142*t)-.004*across*across;
            tuck=vec3(root.x,root.y+width*across,(root.z+roof)*side);
        }
        q=mix(q,tuck,sweep);
    } else if joint==2 {
        feather_normal=vec3(turn_feather(vec2(0.,1.),body.x),0.);
        q=vec3(turn_feather(p.xy+vec2(.17,0.),body.x)-vec2(.17,0.),p.z*body.y);
    } else if joint==5 || joint==10 || joint==11 {
        // The leg was built in the standing frame. Close the toes
        // first, then release the lower leg as the wings open.
        let grip=u.custom[5];
        let flex=u.custom[4].z;
        let toe=grip.xy+vec2(-.012,.011);
        let curl=select(0.,-clamp((p.x-toe.x)*67.,-1.,1.)*flex*.81,joint>=10);
        let digits=toe+turn_feather(p.xy-toe,curl);
        let hinge=vec2(.008,-.073);
        let angle=body.z-grip.w;
        let lift=turn_feather(hinge,-grip.w)+turn_feather(digits-hinge,angle);
        let centre=grip.z*(1.-u.custom[3].z)*smoothstep(.077,.185,-p.y);
        q=vec3(lift,p.z-centre);
        feather_normal=vec3(turn_feather(n.xy,angle+curl),n.z);
    } else if joint==8 || joint==9 {
        let keel=vec3(.014,.014,0.);
        let root=normalize((p-keel)*vec3(.27,1.,1.));
        if charm_shown(29,u.custom[3].w) {
            q-=root*(.0032*harness_pressure(p,u.custom[3].y>.5));
        }
        feather_normal=mix(select(-n,n,dot(n,root)>0.),root,.72);
    } else if joint>=3 && joint<=7 {
        let centre=vec3(.214,.114,0.);
        let nod=motion.xy;
        var normal=n;
        if joint==4 && u.custom[4].x>0. {
            // Flatten the lid into the socket as it crosses the globe.
            let owl=u.custom[3].y>.5;
            let x=(uv.x-4.)*2.5;
            let y=(2.*uv.y-1.-x*select(.14,.18,owl))/.81;
            let dome=max(0.,1.-x*x-y*y);
            let cover=smoothstep(.08,.96,u.custom[4].x);
            let axis=normalize(p-centre);
            // Retain support at the rim as the centre draws back.
            q-=axis*(dome*(.6+.4*dome)*cover*select(.0047,.0069,owl));
            normal=mix(select(-n,n,dot(n,axis)>0.),axis,cover);
        } else if joint==6 && uv.y>=2. {
            // The mouth lining stretches between the fixed upper bill
            // and the rotating jaw. The tongue sits on the lower jaw.
            let root=u.custom[7].zw;
            let flex=select(1.,uv.y-4.,uv.y>=4. && uv.y<=5.);
            let hinge=-u.custom[7].x*flex;
            q=vec3(root+turn_feather(p.xy-root,hinge),p.z);
            normal=vec3(turn_feather(n.xy,hinge),n.z);
        } else if (joint==3 || joint==7) && u.custom[7].y>0. {
            let shape=(p-vec3(.251,.047,0.))*vec3(16.,18.,14.);
            let puff=(1.-smoothstep(.31,1.18,length(shape)))*u.custom[7].y;
            q+=vec3(.0021,-.0053,.041*p.z)*puff;
        }
        q=centre+bow+turn_head(q-centre,nod,body.w,level);
        if joint==7 {
            // Blend each tuft into the curvature of the skull. Preserve
            // the tilt toward its tip without faceting the facial disc.
            let root=normalize((p-centre)*vec3(.76,1.,.89));
            normal=mix(select(-n,n,dot(n,root)>0.),root,.72);
        }
        feather_normal=turn_head(normal,nod,body.w,level);
    }
    let cap=joint==3 || (joint==7 && uv.y<1.5);
    if cap || joint==0 || joint==8 || joint==9 {
        q=neck_plumage(q,cap,select(0.,uv.y,joint==7),bow,level);
    }
    return q;
}

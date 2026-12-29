// Fathom. All material detail and air are evaluated in room metres.
// The first eight floats describe the sun map in training/light.rs.
@group(1) @binding(0) var<storage,read> shafts:array<f32>;
// The drill unit uses one rigid transform per plate group. The buffer is
// zero on the range, during duels and while the Warden is hidden in smoke.
struct Joint { rotation:vec4f, offset:vec4f }
struct Motor {
    at:vec4f, lights:vec4f, joints:array<Joint,15>,
    spine:vec4f, boots:vec4f, weapon:vec4f,
}
@group(1) @binding(1) var<storage,read> motor:Motor;
fn motor_turn(q:vec4f,p:vec3f)->vec3f {
    return p+2.*cross(q.xyz,cross(q.xyz,p)+q.w*p);
}
fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f {
    if u.custom[0].x==3. {
        let joint=motor.joints[u32(uv.y)];
        let extended=vec3f(p.x,p.y*joint.offset.w,p.z);
        return joint.offset.xyz+motor_turn(joint.rotation,extended);
    }
    return p;
}
fn motor_line(p:vec2f,a:vec2f,b:vec2f,r:f32)->f32 {
    let v=b-a;
    let t=clamp(dot(p-a,v)/max(.00001,dot(v,v)),0.,1.);
    return 1.-smoothstep(r*.72,r+.045,distance(p,a+t*v));
}
fn motor_shadow(p:vec2f)->f32 {
    if motor.at.z<.5 || any(abs(p-motor.at.xy)>vec2f(2.5)) {return 0.;}
    let a=motor.spine;
    let f=motor.boots;
    let g=motor.weapon;
    let torso=motor_line(p,a.xy,a.zw,.16);
    let legs=max(motor_line(p,a.zw,f.xy,.08),motor_line(p,a.zw,f.zw,.08));
    return max(max(torso,legs),motor_line(p,g.xy,g.zw,.074));
}

fn port_hash(v:vec2f)->f32{
    let q=fract(v.xyx*vec3f(.1031,.1030,.0973));
    let r=q+dot(q,q.yzx+33.33);
    return fract((r.x+r.y)*r.z);
}
fn port_noise(v:vec2f)->f32{
    let k=floor(v);
    let d=smoothstep(vec2f(0.),vec2f(1.),fract(v));
    let a=mix(port_hash(k),port_hash(k+vec2f(1.,0.)),d.x);
    let b=mix(port_hash(k+vec2f(0.,1.)),port_hash(k+1.),d.x);
    return mix(a,b,d.y);
}
fn port_sky(ray:vec3f,sun:vec3f)->vec3f{
    let horizon=vec3f(.95,.863,.702);
    var sky=mix(horizon,vec3f(.132,.385,.64),smoothstep(-.07,.60,ray.y));
    let p=5.8*ray.xz/(max(.01,ray.y)+.25);
    let clouds=port_noise(p*.61)*.49+port_noise(p*1.4+.721)*.27+port_noise(p*3.37)*.16+port_noise(p*8.4)*.08;
    let w=smoothstep(.492,.702,clouds)*smoothstep(.02,.29,ray.y);
    let glow=max(0.,dot(ray,sun));
    sky=mix(sky,vec3f(1.,.978,.91),w*.72);
    return sky+vec3f(1.,.82,.56)*(.22*pow(glow,8.)+.31*pow(glow,65.)+smoothstep(.9994,.9997,glow));
}

// One float holds the height in 1/1024 m and fractional ground
// occlusion. Filter the visibility after the depth test, never before.
fn sun_sample(ij:vec2i,z:f32,width:i32)->vec2f {
    let sample=shafts[8+ij.y*width+ij.x];
    let h=floor(sample)/1024.;
    return vec2f(smoothstep(z+.021,z+.085,h),fract(sample));
}
fn port_light(p:vec3f,n:vec3f)->vec2f{
    let origin=vec2f(shafts[0],shafts[1]);
    let slope=vec2f(shafts[4],shafts[5]);
    let size=vec2f(shafts[6],shafts[7]);
    let surface_p=p+n*.046;
    let h=surface_p.y-shafts[3];
    let cell=(surface_p.xz+h*slope-origin)*shafts[2]-.5;
    if any(cell<vec2f(0.))||any(cell>=size-1.){return vec2f(1.,0.);}
    let w=i32(size.x);
    let k=vec2i(floor(cell));
    let f=fract(cell);
    let a=mix(sun_sample(k,h,w),sun_sample(k+vec2i(1,0),h,w),f.x);
    let b=mix(sun_sample(k+vec2i(0,1),h,w),sun_sample(k+vec2i(1,1),h,w),f.x);
    let sha=mix(a,b,f.y);
    return vec2f(1.-.92*sha.x,sha.y);
}

// A single reflection from polished range steel. Test the static cover
// from the same packed map as the sun. Only the two small plates trace
// this ray, with no extra render target or copy of the dynamic scene.
fn port_read3(i:u32)->vec3f {
    return vec3f(shafts[i],shafts[i+1u],shafts[i+2u]);
}
fn port_plate(p:vec3f,ray:vec3f,sun:vec3f)->vec3f {
    let start=8u+u32(shafts[6])*u32(shafts[7]);
    let count=u32(shafts[start]);
    let inv=select(vec3f(-1.),vec3f(1.),ray>=vec3f(0.))/max(abs(ray),vec3f(1e-5));
    var t=select(150.,(shafts[3]-p.y)*inv.y,ray.y < -.0001);
    var albedo=vec3f(.18,.194,.19);
    var normal=vec3f(0.,1.,0.);
    for (var i=0u;i<count;i++) {
        let j=start+1u+i*9u;
        let a=(port_read3(j)-p)*inv;
        let b=(port_read3(j+3u)-p)*inv;
        let lo=min(a,b);
        let hi=max(a,b);
        let front=max(max(lo.x,lo.y),lo.z);
        if front>.001 && front<t && front<min(min(hi.x,hi.y),hi.z) {
            t=front;
            normal=-sign(ray)*select(vec3f(0.),vec3f(1.),lo==vec3f(front));
            albedo=port_read3(j+6u);
        }
    }
    if t>=150. {return port_sky(ray,sun);}
    let hit=p+ray*t;
    let diffuse=albedo*(vec3f(.65,.73,.83)+vec3f(.95,.8,.64)*port_light(hit,normal).x*max(0.,dot(sun,normal)));
    return sqrt(diffuse/(diffuse+.81));
}

fn shade(s:VertexOut,base:vec4f)->vec4f{
    let local=vec3f(1.,1.,-1.);
    let p=s.position*local;
    let eye=(u.camera.xyz-s.position)*local;
    let to_eye=normalize(eye);
    let sun=normalize(vec3f(-shafts[4],1.,-shafts[5]));
    let pixel=length(fwidth(p));
    // Health bars and carried weapons use the already-warm ground pipeline.
    // The gun rotates with the player, unlike cover in room coordinates.
    if u.custom[0].x==2. {return base;}
    if u.custom[0].x==1. || u.custom[0].x==3. {
        let rig=u.custom[0].x==3.;
        var normal=s.local_normal;
        var metal=s.local_position;
        if rig {
            let joint=motor.joints[u32(round(s.uv.y))];
            let scale=vec3f(1.,max(.01,joint.offset.w),1.);
            normal=motor_turn(joint.rotation,normal/scale);
            // Undo the joint motion so grime follows the moving panels.
            let inv=joint.rotation*vec4f(-1.,-1.,-1.,1.);
            metal=motor_turn(inv,metal-joint.offset.xyz)/scale;
        }
        let axis=normalize((u.model*vec4f(normal,0.)).xyz)*local;
        let direct=port_light(p,axis).x;
        let diffuse=direct*max(0.,dot(sun,axis));
        let rim=1.-clamp(dot(to_eye,axis),0.,1.);
        let specular=pow(max(0.,dot(to_eye,reflect(-sun,axis))),32.);
        let plane=metal.xz*abs(s.local_normal.y)+metal.xy*abs(s.local_normal.z)+metal.zy*abs(s.local_normal.x);
        let wear=port_noise(plane*43.);
        let clear=1.-smoothstep(.003,.025,pixel);
        let paint=base.rgb*(.90+.17*wear);
        let blemish=port_hash(floor(plane*470.));
        let nick=clear*smoothstep(1.18,1.44,wear+blemish*.47);
        let worn=mix(paint,vec3f(.23,.26,.28),nick);
        var c=worn*(vec3f(.35,.44,.53)*(.76+.24*axis.y)+vec3f(1.42,1.09,.78)*diffuse);
        c+=vec3f(.085,.13,.16)*rim*rim+vec3f(.31,.26,.19)*specular*direct;
        if rig {
            let l=motor.lights;
            let alert=mix(vec3f(1.9,.69,.06),vec3f(7.,.035,.008),l.x);
            let signal=mix(alert,vec3f(.03,2.5,2.9),l.y)*l.w;
            c+=.23*worn*worn.r;
            if s.uv.x>.5 {c=signal+vec3f(1.9,1.1,.38)*l.z;}
            c+=vec3f(.61,.36,.092)*motor.at.w;
        }
        return vec4f(sqrt(c/(c+.78)),1.);
    }
    if length(p)>160. {return vec4f(port_sky(-to_eye,sun),1.);}
    let n=normalize(s.local_normal)*local;
    let projected=p.xz*abs(n.y)+p.xy*abs(n.z)+p.zy*abs(n.x);
    let grain=port_noise(projected*70.)-.5;
    let mottle=port_noise(projected*2.2+grain*.067);
    let salt=port_noise(projected*14.1);
    let dust=port_noise(projected*.62+vec2f(mottle,.0));
    var factor=1.+(dust-.5)*.125+(mottle-.5)*.15+(salt-.5)*.13+grain*.19*(1.-smoothstep(.01,.11,pixel));
    var bare=base.rgb;
    let height=p.y-shafts[3];
    // Surface roles in training::surface_uv. The rear and front of a
    // silver plate reflect, while the steel edge keeps a satin finish.
    let role=u32(round(s.uv.x));
    if role==3u && abs(n.z)>.98 {
        let offset=vec3f(grain,salt-.5,0.)*.003;
        let reflected=port_plate(p,reflect(-to_eye,normalize(n+offset)),sun);
        let patina=vec3f(.43,.66,.71)*factor;
        let silver=mix(patina,reflected*vec3f(.89,1.,1.06),.78);
        return vec4f(silver,1.);
    }
    let lighting=port_light(p,n);
    var sunlit=lighting.x;
    let wall=abs(n.y)<.1;
    let face=vec2f(dot(p.xz,abs(n.zx)),height);
    var occlusion=1.;
    var gloss=.065;
    if abs(height)<.013 && n.y>.98 {
        occlusion=1.-lighting.y;
        sunlit*=1.-.87*motor_shadow(p.xz);
        // Slab edges hold grime. A worn arc of two tyre tracks crosses
        // both the expansion joints and the paint in the loading area.
        let lane=shafts[7]>1000.;
        let tiles=(p.xz+select(vec2f(20.),vec2f(12.,20.),lane))/vec2f(4.,3.);
        let seam=(.5-abs(fract(tiles)-.5))*vec2f(4.,3.);
        let border=min(seam.x,seam.y);
        let yard_dist=length(p.xz-vec2f(6.,-3.));
        let tracks=select(yard_dist-13.,abs(p.x)-7.6,lane);
        let rubber=abs(abs(tracks)-.81);
        let tyre=1.-smoothstep(.095,.18+pixel*.5,rubber);
        let pits=smoothstep(.54,.82,salt*.46+mottle*.37+grain*.31+dust*.17);
        let grind=(1.-smoothstep(0.,.13,border))*(.13+.24*salt);
        factor*=1.-grind-tyre*(.09+.24*dust)-.076*smoothstep(.65,.68,dust);
        if role==8u {
            bare=mix(bare,vec3f(.18,.19,.17),min(1.,pits*.85+tyre*.26));
        }
    } else if role==4u || role==5u {
        // Faults pick out the ledges in the cut rock. The earth bank on
        // the range is finer, with compressed lifts of sand and clay.
        let ledge=(height+.25*mottle+.7*dust+.08*(p.x+p.z))*select(1.2,3.7,role==5u);
        let band=port_noise(vec2f(ledge,face.x*.45));
        let shale=smoothstep(.52,.79,band+.21*(salt-.5));
        bare=mix(bare,bare*vec3f(1.41,1.23,1.07),shale);
        factor*=.7+.5*band+.23*(salt-.5);
        gloss=.016;
    } else if wall && height>=0. && height<4. {
        let streaks=port_noise(face*vec2f(6.,.52)+salt*.03);
        let foot=1.-smoothstep(.015,.42+streaks*.45,height);
        factor*=1.+(streaks-.5)*.24-.31*foot;
        occlusion=1.-.42*foot;
        if role==1u || role==6u {
            let board=floor(height*select(5.45,4.1667,role==6u));
            let fiber=port_noise(vec2f(face.x*1.75,height*71.+board*1.3+mottle*2.));
            let ring=sin(height*137.+dust*12.+fiber*1.6);
            factor*=.91+.38*(fiber-.5)+.17*port_hash(vec2f(board,2.))+.072*ring*(1.-smoothstep(.012,.065,pixel));
            bare=mix(bare,vec3f(.22,.14,.084),.45*foot);
            gloss=.023;
        } else if role==2u {
            let patina=.25*salt+.32*mottle+.38*streaks+.26*foot+.12*grain;
            let rust=smoothstep(.765,.91,patina);
            bare=mix(bare,vec3f(.23,.069,.028),rust*.68);
            let scratch=smoothstep(.71,.87,.64*salt+.26*dust+.21*grain);
            bare=mix(bare,vec3f(.48,.50,.47),scratch*.34*(1.-smoothstep(.018,.073,pixel)));
            gloss=.27*(1.-rust);
        } else if role==7u {
            // Holes left by the form ties in poured concrete, with a
            // small chip at the rim and a dark streak just below.
            let pitch=vec2f(1.18,.65);
            let offset=(fract((face+vec2f(.12,.08))/pitch)-.5)*pitch;
            let r=length(offset)+grain*.007;
            let aa=clamp(pixel*.4,.003,.048);
            let visible=1.-smoothstep(.034,.092,pixel);
            let hole=1.-smoothstep(.021-aa,.021+aa,r);
            let rim=1.-smoothstep(.029-aa,.029+aa,r);
            let trail=(1.-smoothstep(.01,.046,abs(offset.x)))*smoothstep(-.31,-.021,offset.y)*step(offset.y,0.);
            factor*=1.+visible*(.27*rim-.94*hole-.21*trail);
            gloss=.017;
        }
    }
    let sky=vec3f(.38,.52,.72)*(.66+.34*n.y)+vec3f(.14,.103,.061)*(1.-n.y);
    let light=sky*occlusion+vec3f(1.21,.96,.66)*sunlit*max(0.,dot(sun,n));
    let edge=pow(1.-clamp(dot(n,to_eye),0.,1.),3.);
    let white=vec3f(1.,.81,.63)*sunlit*pow(max(0.,dot(reflect(-sun,n),to_eye)),40.);
    var c=bare*light*factor+gloss*white+(.005+(.042+gloss*.38)*edge)*sky*occlusion;
    // Orange and cyan safety markings retain contrast in the shade.
    let safety=select(0.,1.,bare.r>.71 || bare.b>.68);
    c+=safety*bare*.32;
    let d=length(eye);
    let air=select(.006,.0024,shafts[7]>1000.);
    let veil=1.-exp(-air*max(0.,d-9.));
    let pastel=mix(vec3f(.70,.80,.84),vec3f(.99,.86,.71),pow(max(0.,dot(-to_eye,sun)),4.));
    let display=sqrt(c/(c+vec3f(.81)));
    return vec4f(mix(display,pastel,veil),1.);
}

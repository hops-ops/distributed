// Fathom. All material detail and air are evaluated in room metres.
// The first eight floats describe the sun map in training/light.rs.
@group(1) @binding(0) var<storage,read> shafts:array<f32>;
fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f {return p;}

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
    var sky=mix(horizon,vec3f(.18,.474,.685),smoothstep(-.07,.63,ray.y));
    let p=5.8*ray.xz/(max(.01,ray.y)+.25);
    let clouds=port_noise(p*.61)*.49+port_noise(p*1.4+.721)*.27+port_noise(p*3.37)*.16+port_noise(p*8.4)*.08;
    let w=smoothstep(.46,.71,clouds)*smoothstep(.01,.29,ray.y);
    let glow=max(0.,dot(ray,sun));
    sky=mix(sky,vec3f(1.,.978,.91),w*.72);
    return sky+vec3f(1.,.82,.56)*(.22*pow(glow,8.)+.31*pow(glow,65.)+smoothstep(.9994,.9997,glow));
}

fn sun_sample(ij:vec2i,z:f32,width:i32)->f32 {
    let h=shafts[8+ij.y*width+ij.x];
    return smoothstep(z+.021,z+.085,h);
}
fn direct_sun(p:vec3f,n:vec3f)->f32{
    let origin=vec2f(shafts[0],shafts[1]);
    let slope=vec2f(shafts[4],shafts[5]);
    let size=vec2f(shafts[6],shafts[7]);
    let surface_p=p+n*.046;
    let h=surface_p.y-shafts[3];
    let cell=(surface_p.xz+h*slope-origin)*shafts[2]-.5;
    if any(cell<vec2f(0.))||any(cell>=size-1.){return 1.;}
    let w=i32(size.x);
    let k=vec2i(floor(cell));
    let f=fract(cell);
    let a=mix(sun_sample(k,h,w),sun_sample(k+vec2i(1,0),h,w),f.x);
    let b=mix(sun_sample(k+vec2i(0,1),h,w),sun_sample(k+vec2i(1,1),h,w),f.x);
    return 1.-.9*mix(a,b,f.y);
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
    let diffuse=albedo*(vec3f(.65,.73,.83)+vec3f(.95,.8,.64)*direct_sun(hit,normal)*max(0.,dot(sun,normal)));
    return sqrt(diffuse/(diffuse+.81));
}

fn shade(s:VertexOut,base:vec4f)->vec4f{
    let local=vec3f(1.,1.,-1.);
    let p=s.position*local;
    let eye=(u.camera.xyz-s.position)*local;
    let to_eye=normalize(eye);
    let sun=normalize(vec3f(-shafts[4],1.,-shafts[5]));
    let pixel=length(fwidth(p));
    if length(p)>160. {return vec4f(port_sky(-to_eye,sun),1.);}
    let n=normalize(s.local_normal);
    let projected=p.xz*abs(n.y)+p.xy*abs(n.z)+p.zy*abs(n.x);
    let grain=port_noise(projected*70.)-.5;
    let mottle=port_noise(projected*2.2+grain*.067);
    let salt=port_noise(projected*14.1);
    let dust=port_noise(projected*.62+vec2f(mottle,.0));
    var factor=1.+(dust-.5)*.125+(mottle-.5)*.15+(salt-.5)*.13+grain*.19*(1.-smoothstep(.01,.11,pixel));
    var bare=base.rgb;
    let height=p.y-shafts[3];
    if shafts[7]<1000. && abs(n.z)>.98 && distance(bare,vec3f(.38,.71,.77))<.025 {
        let offset=vec3f(grain,salt-.5,0.)*.003;
        let reflected=port_plate(p,reflect(-to_eye,normalize(n+offset)),sun);
        let patina=vec3f(.43,.66,.71)*factor;
        let silver=mix(patina,reflected*vec3f(.89,1.,1.06),.78);
        return vec4f(silver,1.);
    }
    if abs(height)<.013 && n.y>.98 {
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
        if height>.002 {
            bare=mix(bare,vec3f(.18,.19,.17),min(1.,pits*.85+tyre*.26));
        }
    } else if abs(n.y)<.1 && height>=0. && height<4. {
        // Rain streaks on the wall and darker salt deposits at its foot.
        let streaks=port_noise(vec2f((p.x+p.z)*6.,height*.52)+salt*.03);
        factor*=1.+(streaks-.5)*.18-.21*(1.-smoothstep(.03,.45+streaks*.6,height));
    }
    let sunlit=direct_sun(p,n);
    let sky=vec3f(.50,.62,.77)*(.65+.35*n.y)+vec3f(.19,.145,.09)*(1.-n.y);
    let contact=mix(.72,1.,smoothstep(shafts[3],shafts[3]+.44,p.y)+max(0.,n.y)*.84);
    let light=sky*min(contact,1.)+vec3f(1.04,.87,.62)*sunlit*max(0.,dot(sun,n));
    let edge=pow(1.-clamp(dot(n,to_eye),0.,1.),3.);
    let white=vec3f(1.,.81,.63)*sunlit*pow(max(0.,dot(reflect(-sun,n),to_eye)),40.);
    var c=bare*light*factor+.074*white+(.008+.054*edge)*sky;
    // Orange and cyan safety markings retain contrast in the shade.
    let safety=select(0.,1.,bare.r>.71 || bare.b>.68);
    c+=safety*bare*.32;
    let d=length(eye);
    let air=select(.009,.0029,shafts[7]>1000.);
    let veil=1.-exp(-air*max(0.,d-9.));
    let pastel=mix(vec3f(.70,.80,.84),vec3f(.99,.86,.71),pow(max(0.,dot(-to_eye,sun)),4.));
    let display=sqrt(c/(c+vec3f(.81)));
    return vec4f(mix(display,pastel,veil),1.);
}

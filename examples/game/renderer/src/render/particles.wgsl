// Particle materials. u.custom[0] holds Kind, age and the stable birth seed.
// 1 smoke, 2 explosion, 3 flash, 4 impact, 5 splash, 6 fragments, 7 canister.
fn fx_hash(v:vec3f)->f32{
    let a=fract(v*vec3f(.1031,.1030,.0973));
    let b=a+dot(a,a.yzx+33.33);
    return fract((b.x+b.y)*b.z);
}

fn fx_noise(p:vec3f)->f32{
    let i=floor(p);
    let w=smoothstep(vec3f(0.),vec3f(1.),fract(p));
    let a=mix(fx_hash(i),fx_hash(i+vec3f(1,0,0)),w.x);
    let b=mix(fx_hash(i+vec3f(0,1,0)),fx_hash(i+vec3f(1,1,0)),w.x);
    let c=mix(fx_hash(i+vec3f(0,0,1)),fx_hash(i+vec3f(1,0,1)),w.x);
    let d=mix(fx_hash(i+vec3f(0,1,1)),fx_hash(i+vec3f(1)),w.x);
    return mix(mix(a,b,w.y),mix(c,d,w.y),w.z);
}

fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f{
    let fx=u.custom[0];
    if fx.x==6. {
        let config=u.custom[1];
        if uv.x>=config.x+config.y{return vec3f(0.);}
        let hot=uv.x<config.x;
        let phase=vec3f(uv.x,fx.z,.017);
        let phi=uv.x*2.4+fx.z;
        let speed=fx_hash(phase);
        let angle=.24+1.08*fx_hash(phase.yzx);
        let dir=vec3f(cos(phi)*sin(angle),cos(angle),sin(phi)*sin(angle));
        let x=normalize(cross(dir,vec3f(0,1,0)));
        let z=cross(dir,x);
        let span=select(.46,.19,hot);
        let time=min(fx.y*.5,span);
        let rate=select(mix(.47,1.74,speed),mix(config.z,config.w,speed),hot);
        let width=select(.015,.005,hot)*(.64+speed*.72);
        let len=select(.026,.078,hot)*(.56+speed);
        let dart=(p.x*x+p.z*z)*width+dir*uv.y*len;
        // Rotate world down into the frame whose +Y follows the surface.
        let down=-vec3f(u.model[0].y,u.model[1].y,u.model[2].y);
        let accel=select(-u.custom[2].w*0.5,4.9,hot);
        return dir*(rate*time)+down*(accel*time*time)+dart;
    }
    if fx.x==2. {return p*(.46+.79*(1.-pow(1.-fx.y,3.)));}
    return p;
}

// The proxy encloses an optically thick core. The edge breaks up into
// rising eddies. The core is at least as large as the room's sight blocker.
fn fx_volume(s:VertexOut,cloud:bool)->vec4f{
    let age=u.custom[0].y;
    let seconds=select(age*.65,age,cloud);
    let seed=u.custom[0].z;
    let origin=u.model[3].xyz;
    let size=length(u.model[0].xyz)*.5*select(.46+.79*(1.-pow(max(0.,1.-age),3.)),1.,cloud);
    let eye=(u.camera.xyz-origin)/max(.001,size);
    let ray=normalize(s.position-u.camera.xyz);
    let p=(s.position-origin)/max(.001,size);
    let inside=length(eye)<=1.;
    if !inside && dot(p,ray)>.001 {discard;}
    let mid=eye-ray*dot(ray,eye);
    let r=length(mid);
    let thickness=sqrt(max(0.,1.-r*r));
    let core=select(.56,.819,cloud);
    let slide=vec3f(.055,-.225,-.031)*seconds;
    var density=0.;
    var scatter=0.;
    var flame=0.;
    // Integrate four slices along the ray. The drifting detail is in
    // cloud space so rotation, recoil and zoom do not slide the pattern.
    for(var j=0u;j<4u;j++){
        let sample_at=(f32(j)+.5)*.25;
        let q=select(mid+ray*thickness*(sample_at*2.-1.),mix(eye,p,sample_at),inside);
        let cell=q*vec3f(3.7,3.1,3.7)+slide+seed*.39;
        let swell=fx_noise(cell);
        let curl=fx_noise(cell.yzx*2.47+slide*1.6+vec3f(swell,0.,-swell));
        let d=.67*swell+.33*curl;
        let falloff=1.-smoothstep(core-.17,1.02,length(q)+(.46-d)*.3);
        let mass=falloff*(.23+d)*.79;
        let amount=(1.-density)*clamp(mass,0.,1.);
        density+=amount;
        let light=clamp(.29+q.y*.41+(.65-d)*.84+q.z*.09,.0,1.);
        scatter+=light*amount;
        flame+=amount*smoothstep(.34,.89,1.-length(q)*.58+d*.47-age*1.7);
    }
    let fine=fx_noise(p*27.+slide*3.);
    let lighting=scatter/max(.01,density)+.099*(fine-.5);
    var color=mix(vec3f(.155,.20,.222),vec3f(.79,.831,.791),lighting);
    var alpha=max(density,1.-smoothstep(core,core+.093,r));
    if inside {alpha=max(.96,density);color+=vec3f(.061,.074,.078);}
    if cloud && !inside {
        // The cloud is centred a metre above the burst. Fade the thin
        // outer skirt where the front of the proxy meets the floor.
        let skirt=smoothstep(-1.04,-.51,p.y*size+.11*(fine-.5));
        alpha*=skirt;
    }
    if !cloud {
        let fire=clamp(flame/max(.03,density),0.,1.);
        let glow=mix(vec3f(.98,.165,.01),vec3f(1.27,.934,.53),fire*fire);
        color=mix(color*.65,glow,smoothstep(.01,.65,fire));
        alpha*=1.-smoothstep(.32,1.,age);
    }
    return vec4f(color,alpha);
}

fn shade(s:VertexOut,base:vec4f)->vec4f{
    let fx=u.custom[0];
    let age=fx.y;
    if fx.x==1. || fx.x==2. {return fx_volume(s,fx.x==1.);}
    if fx.x==3. {
        let eye=normalize(u.camera.xyz-s.position);
        let center=max(0.,dot(normalize(s.local_position),eye));
        let ember=fx_noise(s.local_position*7.+fx.z);
        let glow=pow(center,2.)*ember;
        return vec4f(base.rgb+glow,center*(1.-age*age));
    }
    if fx.x==6. {
        let hot=s.uv.x<u.custom[1].x;
        let life=select(.92,.38,hot)*(.74+.26*fx_hash(vec3f(s.uv.x,fx.z,0.)));
        let chip=u.custom[2].rgb*(.62+.51*fx_hash(vec3f(s.uv.x,1.,fx.z)));
        let spark=mix(base.rgb*.74,base.rgb+.38,s.uv.y);
        return vec4f(select(chip,spark,hot),1.-smoothstep(.07,life,age));
    }
    if fx.x==7. {
        let n=normalize((u.model*vec4f(s.local_normal,0.)).xyz);
        let light=.47+.55*max(0.,dot(n,normalize(vec3f(-.38,.85,.24))));
        var c=base.rgb;
        switch u32(round(s.uv.x)) {
            case 1u:{c=vec3f(.29,.32,.36);}
            case 2u:{c=vec3f(.076,.083,.074);}
            case 4u:{c=vec3f(.68,.49,.23);}
            case 7u:{c=vec3f(1.,.71,.2);}
            default:{}
        }
        return vec4f(c*light+.07*s.uv.y,1.);
    }
    let r=length(s.local_position.xz);
    if fx.x==5. {
        let ring=1.-smoothstep(.025,.08,abs(r-.17-.7*age));
        return vec4f(vec3f(.77,.89,.98),ring*(1.-age));
    }
    let damage=fx_noise(s.local_position*5.+fx.z);
    let rim=r+.29*(damage-.5);
    let gouge=mix(vec3f(.015,.022,.025),base.rgb,smoothstep(.41,.59,rim));
    let alpha=(1.-smoothstep(.76,.98,rim))*(1.-smoothstep(.7,1.,age));
    return vec4f(gouge*(.69+damage*.45),alpha);
}

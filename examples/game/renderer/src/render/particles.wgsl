// Particle materials. u.custom[0] holds Kind, age and the stable birth seed.
// 1 smoke, 2 explosion, 3 flash, 4 impact, 5 splash, 6 fragments, 7 canister,
// 9 rocket, 10 its trail.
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

// One independent throw per dart. The time is in seconds so a material's
// short-lived sparks cannot stretch to match a longer plume of dust.
fn fx_life(id:f32,hot:bool)->f32{
    let range=select(u.custom[3].zw,u.custom[3].xy,hot);
    return max(.001,mix(range.x,range.y,fx_hash(vec3f(id,u.custom[0].z,3.7))));
}

// Stay slightly clear of the solid ceiling so a camera inside the
// volume can see its clipped cap through the opaque depth test.
fn fx_roof()->f32 {return u.custom[6].x-u.custom[6].y-.01;}

// Seconds since the rocket passed a point of its trail. u.custom[1] has the
// radius of the trail, where on the whole way this leg begins, how much of
// that it is, and the speed.
fn fx_since(along:f32)->f32{
    let leg=u.custom[1];
    let way=length(u.model[1].xyz)/max(.0001,leg.z);
    return max(0.,u.custom[0].y-(leg.y+leg.z*along)*way/max(1.,leg.w));
}

// How much somebody at this point looks along the trail and not at its side.
fn fx_along(at:vec3f)->f32{
    let cosine=dot(normalize(u.model[1].xyz),normalize(at-u.camera.xyz));
    return smoothstep(.95,.998,abs(cosine));
}

fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f{
    let fx=u.custom[0];
    if fx.x==10. {
        // A ribbon that faces the eye. It swells and drifts up as it cools. Who
        // fired it looks along it: there it is as long as it is wide, like a puff.
        let t=fx_since(uv.y);
        let at=(u.model*vec4f(0.,p.y,0.,1.)).xyz;
        let way=normalize(u.model[1].xyz);
        let view=normalize(at-u.camera.xyz);
        let across=normalize(cross(way,view)+.0001*cross(way,vec3f(.6,.01,.8)));
        let on=cross(view,across)*(2.*uv.y-1.)*fx_along(at);
        let wide=u.custom[1].x*(.3+1.1*sqrt(t));
        let shift=wide*(across*uv.x+on)+vec3f(0.,.35*t,0.);
        let long=dot(u.model[1].xyz,u.model[1].xyz);
        return vec3f(dot(shift,u.model[0].xyz),p.y+dot(shift,u.model[1].xyz)/long,dot(shift,u.model[2].xyz));
    }
    if fx.x==2. && u.custom[6].x>0. {
        return vec3f(p.x,min(p.y,fx_roof()/max(.001,length(u.model[1].xyz))),p.z);
    }
    if fx.x!=6. {return p;}
    let counts=u.custom[1];
    let cold=u.custom[2];
    let hot=uv.x<counts.x;
    let t=fx.y;
    if uv.x>=counts.x+counts.y || t>=fx_life(uv.x,hot) {return vec3f(0.);}

    let phase=vec3f(uv.x,fx.z,.017);
    let phi=uv.x*2.4+fx.z;
    let speed=fx_hash(phase);
    let angle=.24+1.08*fx_hash(phase.yzx);
    let dir=vec3f(cos(phi)*sin(angle),cos(angle),sin(phi)*sin(angle));
    let side=vec3f(-sin(phi),0.,cos(phi));
    let rate=mix(select(cold.x,counts.z,hot),select(cold.y,counts.w,hot),speed);
    // Rotate world up into the local frame whose +Y follows the surface.
    let up=vec3f(u.model[0].y,u.model[1].y,u.model[2].y);
    let accel=up*select(fx.w,-9.8,hot);
    let center=dir*rate*t+.5*accel*t*t;
    if u.custom[6].x>0. && center.y>u.custom[6].x {return vec3f(0.);}
    let tangent=dir*rate+accel*t;
    let forward=tangent/max(.0001,length(tangent));
    let normal=cross(forward,side);
    if hot {
        // A short incandescent wake trails the tip along its actual arc.
        let width=.008+.00108*rate;
        let tail=min(.037,t)*(1.-uv.y);
        return center-tangent*tail+(p.x*side+p.z*normal)*width;
    }
    let seed=fx_hash(phase.zxy);
    let size=mix(cold.z,cold.w,seed);
    let spin=seed*6.28+(7.+24.*speed)*t;
    let long=cos(spin)*forward+sin(spin)*normal;
    let across=cross(side,long);
    return center+size*((p.x*side+p.z*across)*.39+long*(uv.y-.5));
}

// The proxy encloses an optically thick core. The edge breaks up into
// rising eddies. The core is at least as large as the room's sight blocker.
fn fx_volume(s:VertexOut,cloud:bool)->vec4f{
    let age=u.custom[0].y;
    let seed=u.custom[0].z;
    let origin=u.model[3].xyz;
    let size=length(u.model[0].xyz)*.5;
    let eye=(u.camera.xyz-origin)/max(.001,size);
    let ray=normalize(s.position-u.camera.xyz);
    let p=(s.position-origin)/max(.001,size);
    let capped=!cloud && u.custom[6].x>0.;
    let roof=fx_roof()/max(.001,size);
    let inside=length(eye)<=1. && (!capped || eye.y<=roof);
    let mid=eye-ray*dot(ray,eye);
    let r=length(mid);
    let thickness=sqrt(max(0.,1.-r*r));
    var entry=select(mid-ray*thickness,eye,inside);
    var exit=select(mid+ray*thickness,p,inside);
    var share=1.;
    if capped {
        // Intersect the spherical ray interval with the half-space below
        // the cap. From inside the camera is the start, even looking up.
        let center=-dot(ray,eye);
        let first=max(0.,center-thickness);
        let last=center+thickness;
        var begin=first;
        var end=last;
        if abs(ray.y)<.00001 {
            if eye.y>roof {discard;}
        } else {
            let cut=(roof-eye.y)/ray.y;
            if ray.y>0. {end=min(end,cut);} else {begin=max(begin,cut);}
        }
        if end<=begin {discard;}
        // Only the near proxy surface contributes for an outside eye.
        // A flattened cap need not have a radial surface normal.
        if !inside && dot(p-eye,ray)>.5*(begin+end) {discard;}
        entry=eye+ray*begin;
        exit=eye+ray*end;
        share=clamp((end-begin)/max(.0001,last-first),0.,1.);
    } else if !inside && dot(p,ray)>.001 {discard;}
    // A grazing ray traverses less soot. Without the path length,
    // the enclosure of an airburst leaves a hard circular edge.
    let path=select(smoothstep(0.,.79,thickness),1.,cloud || inside)*share;
    let core=select(.47,.819,cloud);
    let slide=select(vec3f(.54,-2.79,.23),vec3f(.055,-.225,-.031),cloud)*age;
    var density=0.;
    var scatter=0.;
    var flame=0.;
    // Integrate four slices along the ray. The drifting detail is in
    // cloud space so rotation, recoil and zoom do not slide the pattern.
    for(var j=0u;j<4u;j++){
        let sample_at=(f32(j)+.5)*.25;
        let q=mix(entry,exit,sample_at);
        // The core expands while the outer folds turn back up its sides.
        // Neither the curl nor the turbulence affects gameplay smoke.
        var cell=q*vec3f(3.7,3.1,3.7)+slide+seed*.39;
        if !cloud {
            let roll=1.-exp(-8.*age);
            cell+=roll*vec3f(q.x*q.y,.38-dot(q.xz,q.xz),q.y*q.z)*1.8;
        }
        let swell=fx_noise(cell);
        let curl=fx_noise(cell.yzx*2.47+slide*1.6+vec3f(swell,0.,-swell));
        let d=.67*swell+.33*curl;
        var edge=length(q)+(.46-d)*select(1.34,.3,cloud);
        var detail=.5;
        if !cloud {
            detail=fx_noise(cell*4.8+vec3f(1.3*swell,2.*curl,age));
            edge+=.043+.3*max(.0,-q.y)+.18*(.5-detail);
        }
        let falloff=1.-smoothstep(core-.17,select(.91,1.02,cloud),edge);
        let mass=falloff*(.23+d)*.79*path;
        let amount=(1.-density)*clamp(mass,0.,1.);
        density+=amount;
        let light=clamp(.29+q.y*.41+(.65-d)*.84+q.z*.09,.0,1.);
        scatter+=light*amount;
        if !cloud {
            // Hot pockets roll out of a bright core. The near layer of
            // soot can hide one pocket without cooling the whole shell.
            let heat=1.13-length(q)*.69+(curl-.46)*1.1+(swell-.55)*.8-age*2.24
                +.43*(detail-.5);
            flame+=amount*smoothstep(.04,.84,heat);
        }
    }
    let fine=fx_noise(p*27.+slide*3.);
    let lighting=scatter/max(.01,density)+.099*(fine-.5);
    var color=mix(vec3f(.155,.20,.222),vec3f(.79,.831,.791),lighting);
    // Only gameplay smoke must remain opaque across its sight blocker.
    var alpha=select(density,max(density,1.-smoothstep(core,core+.093,r)),cloud);
    if inside {alpha=max(.96*share,density);color+=vec3f(.061,.074,.078);}
    if cloud && !inside {
        // The cloud is centred a metre above the burst. Fade the thin
        // outer skirt where the front of the proxy meets the floor.
        let skirt=smoothstep(-1.04,-.51,p.y*size+.11*(fine-.5));
        alpha*=skirt;
    }
    if !cloud {
        // Fold over before the proxy's tangent. A thin noisy skin at
        // grazing angles otherwise traces a perfect spherical outline.
        if !inside {
            let edge=r+.24*(.5-fx_noise(p*4.4+slide+seed*.39))+.08*(.5-fine);
            alpha*=1.-smoothstep(.59,.95,edge);
        }
        let fire=clamp(flame/max(.03,density),0.,1.);
        let soot=mix(vec3f(.04,.035,.031),vec3f(.39,.34,.3),lighting);
        let hot=smoothstep(.08,.94,fire);
        let glow=vec3f(1.25+.62*hot,.16+.88*hot*hot,.026+.48*pow(hot,5.));
        color=mix(soot,glow,smoothstep(.015,.54,fire));
        alpha*=(1.-smoothstep(.24,1.,age))*(1.-.31*smoothstep(.37,.82,age));
        if !inside && u.custom[0].w>=0. {
            let above=p.y*size+u.custom[0].w;
            alpha*=smoothstep(-.02,.25,above+.083*(fine-.5));
        }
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
        let t=age/fx_life(s.uv.x,hot);
        let chip=mix(u.custom[4],u.custom[5],fx_hash(vec3f(s.uv.x,1.,fx.z)));
        let spark=vec4f(mix(base.rgb*.68,base.rgb*2.+.95,s.uv.y),.48+.52*s.uv.y);
        let fragment=select(chip,spark,hot);
        return vec4f(fragment.rgb,fragment.a*(1.-smoothstep(.32,1.,t)));
    }
    if fx.x==10. {
        let t=fx_since(s.uv.y);
        let cell=s.position*vec3f(1.9,1.9,1.9)+fx.z*.39;
        let swell=fx_noise(cell-vec3f(0.,.5*t,0.));
        let fine=fx_noise(cell*3.1+swell*1.7);
        let along=fx_along(s.position);
        let off=length(vec2f(s.uv.x,(2.*s.uv.y-1.)*along));
        let body=1.-smoothstep(.25,1.,off+.62*(swell-.5)+.34*(fine-.5));
        // Its head comes out of the nozzle, and nobody looks through the near end.
        let near=smoothstep(.5,3.5,length(s.position-u.camera.xyz));
        let thin=body*(.35+.65*fine)*.9*exp(-.95*t)*smoothstep(0.,.02,t)*near;
        // There is more of it on the way of a look along it.
        let alpha=1.-pow(1.-thin,1.+2.*along);
        let smoke=mix(vec3f(.36,.36,.37),vec3f(.80,.79,.77),.25+.5*swell+.35*(fine-.5));
        return vec4f(mix(smoke,vec3f(1.5,.62,.16),exp(-26.*t)),alpha);
    }
    if fx.x==7. || fx.x==9. {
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

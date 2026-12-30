// Reuse the downwash batch. The first contact stays fixed while the
// engine slides away, so the dust, sparks and smoke have distinct origins.
fn collision(st:AirframeState,heli:bool,id:f32,p:vec2<f32>,right:vec3<f32>,up:vec3<f32>,
             a:f32,r:f32)->vec3<f32>{
    let t=st.impact.w;
    let at=st.impact.xyz;
    let theta=a*TAU_F;
    let radial=vec3(cos(theta),0.,sin(theta));
    let wind=vec3(st.flow.x,0.,st.flow.y);
    let card=right*p.x+up*p.y;
    let lift=vec3(0.,1.,0.);
    let b=spark(vec2(id+44.26,7.53));
    let wet=at.y<=-3.92;

    if !wet && id<56. {
        // A low ring of dust rolls across the ground.
        let life=t-.18*r;
        if life<=0. || life>=1.93 {return at;}
        let k=life/1.93;
        let reach=(1.-exp(-2.73*life))*(2.33+5.93*b);
        let centre=at+radial*reach+lift*(.11+r*life*.31)+wind*k*.32;
        let radius=(.71+.6*r+1.36*k)*sin(3.14159*k);
        return centre+(right*p.x+up*p.y*.67)*radius;
    }
    if wet {
        // Water sheets rise at the point of entry and break into
        // smaller droplets which fall back under gravity.
        let drop=id>=140.;
        let life=t-.27*b;
        let vy=select(2.91,4.62,drop)+r*4.29;
        let h=life*(vy-4.905*life);
        if life<0. || h<0. {return at;}
        let shove=st.site.xyz-at;
        let speed=1.15+4.6*b;
        let crest=at+vec3(shove.x,0.,shove.z)*(.12+.48*r)+radial*(.65+life*speed);
        let jet=crest+.22*life*wind+lift*h;
        let tangent=radial*speed+lift*(vy-9.81*life);
        let size=select(.27+.31*b,.014+.035*b,drop);
        let sheet=card+tangent*p.y*select(.16,.46,drop);
        return jet+sheet*size*smoothstep(.0,.36,h);
    }
    if id>=196. {
        // Short trails tangent to the ballistic path of each fragment.
        let life=t-.21*b;
        let launch=radial*(3.+r*14.)+lift*(1.2+b*6.7);
        let centre=at+life*launch+lift*(.14-4.905*life*life);
        if life<0. || centre.y<at.y || flight.clock.y>.5 {return at;}
        let velocity=launch-lift*(life*9.81);
        let across=normalize(right*(dot(velocity,up)+.0001)-up*dot(velocity,right));
        return centre+across*p.x*(.013+.017*b)+velocity*p.y*.013;
    }
    let flame=id>=144.;
    let duration=select(1.83+.48*b,.43+.3*b,flame);
    let life=fract(t/duration-r)*duration;
    if life>t {return at;}
    let k=life/duration;
    let vent=engineVent(st,heli);
    // Approximate previous engine positions on the decelerating slide.
    let slide=(1.-exp(-2.7*(t-life)))/max(.001,1.-exp(-2.7*t));
    let origin=vent+(at-st.site.xyz)*(1.-slide);
    let drift=wind*life*(.12+.48*k)+radial*(.29+.54*life);
    let heat=select(1.,combustion(st),flame);
    let radius=select(.28+1.84*k,.23+.34*a,flame)*sin(3.14159*k)*heat;
    let centre=origin+drift+lift*(life*(2.38+1.86*a));
    return centre+(card+up*p.y*select(.0,1.21,flame))*radius;
}

fn collisionColor(s:VertexOut,st:AirframeState)->vec4<f32>{
    let id=f32(s.instance_index);
    let wet=st.impact.y<=-3.92;
    let t=st.impact.w;
    let sky=flight.light.yzw;
    let q=s.uv1;
    let d=dot(q,q);
    if id>=196. && !wet {
        let core=1.-smoothstep(.08,.85,d);
        let hot=mix(vec3(.95,.28,.041),vec3(1.,.928,.549),core);
        return vec4(hot,core*(1.-smoothstep(.17,1.36,t)));
    }
    if d>=1. {return vec4(0.);}
    let grain=value2(q*2.82+id);
    let churn=value2(q*6.13+vec2(id-grain,t*.56));
    let cloud=.66*grain+.34*churn;
    let edge=1.-smoothstep(.05,.87,d+.5*(cloud-.38));
    if wet {
        let foam=mix(vec3(.483,.724,.788),vec3(.958,.986,1.),cloud);
        let spray=smoothstep(.13,.64,grain+.39*churn)*edge;
        return vec4(foam*sky,spray*select(.53,.94,id>=140.)*(1.-smoothstep(.66,1.91,t)));
    }
    if id<56. {
        return vec4(mix(vec3(.373,.288,.212),vec3(.774,.716,.623),cloud)*sky,
            edge*.237*(1.-smoothstep(.33,1.87,t)));
    }
    if id>=144. {
        let bulb=.5-.5*q.y;
        let burn=smoothstep(.21,.84,bulb+.69*(churn-.48));
        let flame=mix(vec3(.998,.196,.018),vec3(1.,.921,.455),burn*burn);
        return vec4(flame,edge*burn*.53);
    }
    let height=s.position.y-st.impact.y;
    let coal=vec3(.074,.071,.069);
    let sun=mix(.38,.93,smoothstep(0.,4.6,height));
    let smoke=mix(coal,vec3(.46,.469,.489),cloud*sun)*sky;
    let ember=vec3(.711,.203,.029)*max(0.,1.-height*.34)*combustion(st);
    return vec4(smoke+ember,edge*.209*(1.-smoothstep(3.45,8.,height)));
}

// A continuous pair of condensation filaments. Sample each station
// in world space so the wake keeps twisting behind a rolling plane.
// The live point bridges the gap to the last fixed-time measurement.
fn trailTime(root:u32,j:u32)->f32{
    return max(0.,f32(j)-1.+flight.wake[root].span.w)*.04;
}
fn tipAt(st:AirframeState,root:u32,j:u32,side:f32)->vec3<f32>{
    let k=flight.wake[root+j];
    let age=trailTime(root,j);
    let t=age*1.78;
    let wind=vec3(st.flow.x,-.59,st.flow.y);
    let theta=(flight.clock.x-age)*18.61+side*1.44;
    let drift=age*wind+t*t*.135*vec3(sin(theta),cos(theta),sin(theta*.56));
    return k.centre.xyz+side*k.span.xyz*(1.-.044*t*t)+drift;
}
fn vortex(st:AirframeState,root:u32,id:u32,p:vec2<f32>)->vec3<f32>{
    if st.stick.w<.5 {return st.site.xyz;}
    let side=select(-1.,1.,id>=15u);
    let j=(id%15u)+select(0u,1u,p.y>0.);
    let at=tipAt(st,root,j,side);
    let before=tipAt(st,root,max(j,1u)-1u,side);
    let after=tipAt(st,root,min(j+1u,15u),side);
    let across=cross(after-before,u.camera.xyz-at);
    let right=across*inverseSqrt(max(1e-9,dot(across,across)));
    let level=flight.wake[root+j].centre.w;
    let radius=(.043+.49*trailTime(root,j))*(.45+.55*level);
    return at+right*p.x*radius;
}
fn condensation(s:VertexOut,root:u32,id:u32)->vec4<f32>{
    let j=id%15u;
    let t=.5+.5*s.uv1.y;
    let life=mix(trailTime(root,j),trailTime(root,j+1u),t);
    let pressure=mix(flight.wake[root+j].centre.w,flight.wake[root+j+1u].centre.w,t);
    let fringe=smoothstep(.0,.043,life)*(1.-smoothstep(.08,.56,life));
    let swirl=value2(vec2((flight.clock.x-life)*18.,s.uv1.x+.3*f32(id/15u)));
    let d=abs(s.uv1.x+(swirl-.5)*life);
    let veil=1.-smoothstep(.07,.96,d);
    let core=1.-smoothstep(.01,.34,d);
    let haze=pressure*fringe*(.214*veil+.29*core)*(.59+.67*swirl);
    return vec4(vec3(.846,.924,.973)*flight.light.yzw,haze);
}

// One instanced batch per nearby vehicle. Particle age, advection and
// orientation come entirely from the frame, including paused effects.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let slot=u32(u.custom[0].x)-1u;
    let state=flight.craft[slot];
    if vertex_instance_index>=256u {
        return vortex(state,(slot/2u)*16u,vertex_instance_index-256u,p.xy);
    }
    let id=f32(vertex_instance_index);
    let seed=vec2(id,f32(slot)+.61);
    let r=spark(seed);
    let a=spark(seed.yx+5.);
    let wreck=state.rotor.z==6.;
    let plane=(slot%2u)==1u;
    let t=clockTime();
    let age=fract(t*(.34+.57*a)+r);
    let theta=TAU_F*a+age*.65;
    let side=select(-1.,1.,fract(id*.5)>.1);
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    if wreck && state.impact.w>=0. {
        return collision(state,!plane,id,p.xy,right,up,a,r);
    }
    if state.rotor.y<=.002 && state.systems.y==0. {return state.site.xyz;}
    var delta=vec3(cos(theta),0.,sin(theta))*(1.15+age*(6.+5.*r));
    var size=.19+age*1.83;
    delta.y=.12+age*age*(.83+r);
    let smoke=state.systems.y>0. && id<112.;
    if smoke {
        // Oil trails leave the cowling and drift in the same air the
        // pilot feels. A short-lived contact burst hugs the ground.
        let h=select(2.54,1.39,plane);
        let cowl=select(-1.09,1.41,plane);
        let life=age*(1.45+.42*a);
        // The initial impulse is at least as large as the damage. As
        // it decays, expose progressively older puffs along the trail.
        let grown=1.-min(1.,state.systems.z/max(.001,state.systems.y));
        if life>select(1.9*grown,state.rotor.w,wreck) {return state.site.xyz;}
        let swirl=vec2(cos(theta),sin(theta))*(.08+.64*life);
        let local=vec2(cowl-life*state.air.x,side*.36);
        let drift=turn2(local,state.site.w)*vec2(1.,-1.)+state.flow.xy*life+swirl;
        let alt=state.site.y+h+(1.97+.68*r-state.air.y)*life;
        let radius=(.079+1.54*age)*smoothstep(0.,.08,age);
        return vec3(state.site.x+drift.x,max(alt,state.air.z+.21),state.site.z+drift.y)+
            (right*p.x+up*p.y)*radius;
    }
    if wreck {return state.site.xyz;}
    if plane {
        let pos=turn2(vec2(-1.12-age*(3.+8.*r),side*(1.+age*a)),state.site.w);
        delta=vec3(pos.x,.04+age*age*1.5,-pos.y);
        size*=.63;
        // One short puff per contact patch. Its centre stays near the
        // touchdown point as the wheels and aircraft roll away from it.
        if id>=128. {
            let elapsed=state.rotor.w;
            if elapsed>.78 || state.rotor.z!=3. {return state.site.xyz;}
            let life=max(0.,elapsed-.146*r);
            let width=.13+life*1.29;
            let trail=turn2(vec2(-1.12-life*state.air.x+(a-.5)*width*2.,
                side*1.139+sin(theta)*width*.46),state.site.w);
            delta=vec3(trail.x,.03+life*(.84+.58*r),-trail.y);
            size=width*smoothstep(.0,.05,life);
        }
    }
    return vec3(state.site.x,state.air.z,state.site.z)+delta+
        (right*p.x+up*p.y)*size*sin(age*3.1415926);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let slot=u32(u.custom[0].x)-1u;
    if s.instance_index>=256u {
        return condensation(s,(slot/2u)*16u,s.instance_index-256u);
    }
    let state=flight.craft[slot];
    if state.rotor.z==6. && state.impact.w>=0. {return collisionColor(s,state);}
    let wash=state.air.z<=-3.98;
    let mist=mix(vec3(.745,.676,.554),vec3(.854,.905,.926),f32(wash));
    let grain=value2(s.uv1*3.+f32(s.instance_index));
    let r=dot(s.uv1,s.uv1);
    if state.systems.y>0. && s.instance_index<112u {
        let edge=1.-smoothstep(.012,.84,r+(grain-.5)*.29);
        let alpha=edge*.133*sqrt(state.systems.y)*(.31+grain);
        return vec4(mix(vec3(.089,.106,.123),vec3(.39,.418,.43),grain),alpha);
    }
    let tyre= (u32(u.custom[0].x)%2u)==0u && s.instance_index>=128u;
    let slip=(1.-smoothstep(.117,.77,state.rotor.w))*smoothstep(10.,26.,state.air.x);
    let amount=(1.-smoothstep(.04,.94,r))*(.32+grain)*select(state.rotor.y,slip*1.45,tyre);
    let vapor=select(mist,vec3(.853,.864,.87),tyre);
    return vec4(vapor*flight.light.yzw,amount*.039);
}

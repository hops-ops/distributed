// One instanced batch per nearby vehicle. Particle age, advection and
// orientation come entirely from the frame, including paused effects.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let slot=u32(u.custom[0].x)-1u;
    let state=flight.craft[slot];
    let id=f32(vertex_instance_index);
    let seed=vec2(id,f32(slot)+.61);
    let r=spark(seed);
    let a=spark(seed.yx+5.);
    let wreck=state.rotor.z==6.;
    let plane=(slot%2u)==1u;
    let t=select(clockTime(),state.rotor.w,wreck);
    let age=fract(t*(.34+.57*a)+r);
    let theta=TAU_F*a+age*.65;
    let side=select(-1.,1.,fract(id*.5)>.1);
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    var delta=vec3(cos(theta),0.,sin(theta))*(1.15+age*(6.+5.*r));
    var size=.19+age*1.83;
    delta.y=.12+age*age*(.83+r);
    if plane {
        let pos=turn2(vec2(-.53-age*(3.+8.*r),side*(1.+age*a)),state.site.w);
        delta=vec3(pos.x,.04+age*age*1.5,-pos.y);
        size*=.63;
        // One short puff per contact patch. Its centre stays near the
        // touchdown point as the wheels and aircraft roll away from it.
        if !wreck && id>=128. {
            let elapsed=state.rotor.w;
            if elapsed>.78 || state.rotor.z!=3. {return state.site.xyz;}
            let life=max(0.,elapsed-.146*r);
            let width=.13+life*1.29;
            let trail=turn2(vec2(-.53-life*state.air.x+(a-.5)*width*2.,
                side*1.139+sin(theta)*width*.46),state.site.w);
            delta=vec3(trail.x,.03+life*(.84+.58*r),-trail.y);
            size=width*smoothstep(.0,.05,life);
        }
    }
    if wreck {
        delta=vec3(cos(theta)*age*2.+age*2.8,age*(4.+6.*r),sin(theta)*age*2.);
        size=.42+2.9*age;
    }
    let baseHeight=select(state.air.z,state.site.y,wreck);
    return vec3(state.site.x,baseHeight,state.site.z)+delta+
        (right*p.x+up*p.y)*size*sin(age*3.1415926);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let state=flight.craft[u32(u.custom[0].x)-1u];
    let wreck=state.rotor.z==6.;
    let wash=state.air.z<=-3.98;
    let h=s.position.y-state.site.y;
    let mist=mix(vec3(.745,.676,.554),vec3(.854,.905,.926),f32(wash));
    let plume=mix(vec3(1.,.433,.069),vec3(.155,.15,.145),smoothstep(.2,2.4,h));
    let grain=value2(s.uv1*3.+f32(s.instance_index));
    let r=dot(s.uv1,s.uv1);
    let tyre=!wreck && (u32(u.custom[0].x)%2u)==0u && s.instance_index>=128u;
    let slip=(1.-smoothstep(.117,.77,state.rotor.w))*smoothstep(10.,26.,state.air.x);
    let amount=(1.-smoothstep(.04,.94,r))*(.32+grain)*select(state.rotor.y,slip*1.45,tyre);
    let vapor=select(mist,vec3(.853,.864,.87),tyre);
    return vec4(select(vapor,plume,wreck),amount*select(.039,.325,wreck));
}

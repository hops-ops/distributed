// A small screen-facing halo sits on each lens. Keep the cards in
// aircraft space so the airframe and other aircraft still occlude them.
fn lensCard(at:vec3<f32>,n:vec3<f32>,lamp:f32,st:AirframeState)->vec3<f32>{
    if st.engine.z<.015 || st.rotor.z==6. {return at;}
    let camera=aircraftFrame(u.camera.xyz-st.site.xyz,st);
    let look=camera-at;
    let d=length(look);
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let offset=right*sign(n.x)+up*sign(n.y);
    let width=select(.324,.691,lamp==42.)+min(1.5,.016*d);
    return at+aircraftFrame(offset,st)*width+look*(.078/max(.1,d));
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let tail=u32(u.custom[0].x);
    if tail>0u && tail%2u==1u && uv.y>0. {
        return bladeMotion(p,uv.y,flight.craft[tail-1u]);
    }
    if tail>0u && tail%2u==0u && abs(p.z)>2.1 && p.y>2.02 {
        // Cantilever beyond the lift strut. The lamp, tip fairing and
        // aileron share the same deflection as the loaded spar.
        let st=flight.craft[tail-1u];
        let span=clamp((abs(p.z)-2.1)/3.4,0.,1.);
        let load=smoothstep(.0,1.4,st.site.y-st.air.z)*smoothstep(7.,22.,st.flow.z);
        let vibration=sin(flight.clock.x*31.+p.z)*st.systems.w*(1.-flight.clock.y);
        let bend=.075*load*(1.+abs(st.engine.y))+.064*vibration-.16*st.systems.y;
        let flex=p+vec3(0.,span*span*(bend-.028),0.);
        if uv.x>=40. {return lensCard(flex,n,uv.x,st);}
        return flex;
    }
    if uv.x>=40. {return lensCard(p,n,uv.x,flight.craft[tail-1u]);}
    // Under load the articulated blades rise from the rotating
    // cuffs. Bend the swept surface in hub space with the same power.
    if uv.x==16. && p.y>2.86 && (u32(u.custom[0].x)%2u)==1u {
        let fan=flight.craft[u32(u.custom[0].x)-1u];
        let span=p.xz+vec2(.18,0.);
        let flap=.011*dot(span,vec2(-fan.engine.x,fan.engine.y));
        return p+vec3(0.,rotorCone(fan)*length(span)/5.19+flap,0.);
    }
    return p;
}

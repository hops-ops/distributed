// Both the shadow and color pipelines call vesper_deform after skinning. Work in
// model metres, using UVs and the animated position available to both passes.
fn vesper_knot(p:vec3<f32>,i:i32)->vec3<f32> {
    if i<=0 {return vec3(0.);}
    let k=min(6,i)-1;
    let offset=u.custom[10+k];
    let row=select(k,select(5,k+4,k>3),k>=3);
    let q=u.custom[row].xyz;
    return offset.xyz+2.*cross(q,cross(q,p)+offset.w*p);
}
fn vesper_tail(p:vec3<f32>,t:f32)->vec3<f32>{
    let at=6.*clamp(t,0.,1.);
    let i=i32(min(5.,floor(at)));
    let f=at-f32(i);
    let a=vesper_knot(p,i-1);
    let b=vesper_knot(p,i);
    let c=vesper_knot(p,i+1);
    let d=vesper_knot(p,i+2);
    return b+.5*f*(c-a+f*(2.*a-5.*b+4.*c-d+f*(3.*(b-c)+d-a)));
}

fn vesper_scarf(row:i32,edge:f32)->vec3<f32> {
    if row<=0 {return vec3(0.);}
    let slot=8+2*min(3,row);
    return mix(u.custom[slot].xyz,u.custom[slot+1].xyz,edge);
}
fn vesper_sway(position:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    let kind=u.custom[7].x;
    let t=clamp(uv.y,0.,1.);
    let state=u.custom[4];
    let style=u.custom[8].w;
    let wet=u.custom[7].z;
    let loose=select(1.,1.43,kind==5.);
    let breeze=sin(state.w*6.41+position.z*28.+position.x*21.-8.*t);
    var motion=state.xyz*loose*(1.+(.21-.13*wet)*breeze);
    if style==4. {
        return vesper_tail(position,t)+motion*t*t*.41;
    }
    if u.custom[11].w>0. {
        // The crown and both sides lag independently around the shaped
        // skull. Blend in head space so the motion follows a turning head.
        let side=dot(position-u.custom[10].xyz,u.custom[11].xyz);
        let right=smoothstep(.015,.09,side);
        let left=smoothstep(.015,.09,-side);
        var region=(1.-right-left)*u.custom[12].xyz+right*u.custom[13].xyz+left*u.custom[14].xyz;
        let from_head=position-u.custom[10].xyz;
        let radius=length(from_head);
        let outward=from_head/max(radius,1.e-5);
        // Locks against the scalp can bend sideways, but cannot collapse
        // into it as a gust or a sudden turn reverses the spring.
        region-=outward*min(0.,dot(outward,region))*(1.-smoothstep(.12,.21,radius));
        motion=mix(motion,region*loose,.82);
        if kind==4. && uv.x>20. {return vec3(0.);}
    }
    // Natural bob, short swept hair, ties and stiff upright crest have
    // different free lengths. All roots are exactly pinned at t=0.
    let length=select(select(.21,.09,style==1.),.63,style==2.);
    var free=select(length,1.27,style==5.);
    if style==6. {free=.11;}
    if style==7. || style==9. {free=.31;}
    if style==8. {free=.76;}
    if style==15. {free=.5;}
    if style==10. || style==12. || style==13. {free=.87;}
    if style==11. {free=1.19;}
    return motion*free*t*t;
}
fn vesper_deform(position:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let kind=u.custom[7].x;
    // In the eye camera keep the shoulder harness and collar aft of
    // the eyepoint, without moving the animated wrists or lower body.
    if u.custom[3].w>0. {
        let chest=smoothstep(1.02,1.38,position.y)*(1.-smoothstep(.184,.356,position.z));
        return position-vec3(0.,.027,.161)*chest;
    }
    if kind==14. {
        let at=clamp(uv.y,0.,1.)*3.;
        let i=i32(min(2.,floor(at)));
        let f=at-f32(i);
        let a=vesper_scarf(i-1,uv.x);
        let b=vesper_scarf(i,uv.x);
        let c=vesper_scarf(i+1,uv.x);
        let d=vesper_scarf(i+2,uv.x);
        let travel=b+.5*f*(c-a+f*(2.*a-5.*b+4.*c-d+f*(3.*(b-c)+d-a)));
        let flutter=sin(uv.x*9.1+uv.y*13.3-u.custom[5].w*6.7)*uv.y;
        return position+travel+u.custom[5].xyz*flutter*.66;
    }
    if kind==4. || kind==5. || (kind==13. && u.custom[8].w==12.) {
        return position+vesper_sway(position,uv);
    }
    // Threaded edges in the everyday jersey are free while shoulder
    // seams and the collar remain pinned. Coordinates follow the pattern
    // in sewn metres, including the turned-under hem and inner cuff.
    if u.custom[12].w>0. && kind==8. && u.custom[8].w==33. {
        let piece=round(uv.x);
        var shift=vec3(0.);
        if piece<1.5 {
            let weight=1.-smoothstep(.023,.24,uv.y);
            let across=abs(uv.x-piece);
            let ripple=sin(31.*across+12.*uv.y-3.7*u.custom[5].w);
            shift=u.custom[12].xyz*weight*(.44+.15*ripple);
        } else if piece<3.5 {
            let weight=1.-smoothstep(.024,.11,uv.y);
            shift=mix(u.custom[13].xyz,u.custom[14].xyz,step(2.5,piece))*weight*.46;
        }
        return position+shift;
    }
    if u.custom[12].w>0. && kind==9. && u.custom[8].w!=32. {
        // Denim has its own shorter and stiffer response near each ankle.
        // The knee and waistband remain on the skinning and the garment
        // barely lifts above the boot as the foot changes direction.
        let weight=smoothstep(.045,.145,position.y)*(1.-smoothstep(.28,.62,position.y));
        let side=smoothstep(-.055,.055,position.x);
        let cuff=mix(u.custom[10].xyz,u.custom[15].xyz,side);
        return position+cuff*weight*.25;
    }
    if u.custom[12].w>0. && kind==9. && u.custom[8].w==32. {
        let sleeve=smoothstep(.23,.38,abs(position.x));
        let hem=(1.-smoothstep(1.02,1.24,position.y))*(1.-sleeve);
        let arm=mix(u.custom[14].xyz,u.custom[13].xyz,smoothstep(-.12,.12,position.x));
        return position+hem*.24*u.custom[12].xyz+sleeve*.22*arm;
    }
    if kind==8. || kind==10. || (kind==11. && u.custom[8].w==1.) {
        let wind=u.custom[5];
        // The uv of the T-shirt is its pattern, and jumps at the seams. Where it is does not.
        let at=select(uv,position.xy,u.custom[8].w==33.);
        let wave=sin(35.*at.x+wind.w*5.3+at.y*16.);
        let waist=1.-smoothstep(.991,1.18,at.y);
        let cuff=smoothstep(.22,.34,abs(at.x))*(1.-smoothstep(1.31,1.45,at.y));
        let leg=1.-smoothstep(.621,.89,at.y);
        let tension=select(select(max(waist*.28,cuff*.21),leg*.16,kind==11.),.124,kind==10.);
        let lift=tension*(.72+.35*wave)*length(wind.xyz);
        return position+wind.xyz*tension+vec3(0.,lift,.23*lift*wave);
    }
    return position;
}

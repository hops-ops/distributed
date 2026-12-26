// Big stones that masons squared: sandstone, granite and limestone. A narrow
// margin is dressed smooth around each face, and the middle keeps the marks of
// the point.
fn ashlar(c:Cut,kind:i32)->Finish{
    let q=c.own;
    let size=select(select(2.1,1.7,kind==3),1.3,kind==1);
    let rock=bedrock(q*size,vec2(select(0.,1.,kind!=1),0.),vec3(0.,c.up*.8,0.),c.away*size,0.);
    let grey=dot(rock.color,vec3(.2126,.7152,.0722));
    let pick=fract(c.tone*5.1);
    var own=mix(vec3(.560,.430,.285),vec3(.600,.525,.410),pick);
    if kind==1 {own=vec3(.46,.45,.44)*mix(.80,1.18,pick);}
    if kind==3 {own=mix(vec3(.620,.585,.500),vec3(.700,.675,.600),pick);}
    var color=mix(own*(.50+1.10*grey),rock.color,select(.10,.30,kind==1));
    var relief=rock.relief*.22;
    // Marks of the point within the margin.
    let within=smoothstep(.030,.046,c.edge);
    let peck=stone_noise(q+vec3(0.,.35*q.x,0.),1500.)-.5;
    relief+=(.0060*within+.0050*within*peck)*(1.-c.fresh);
    color*=1.+.10*peck*within*fine(c,.03);
    // Fine joints, and dirt along them.
    let seam=joint(c,.004)*(1.-c.fresh);
    relief-=.010*seam;
    color*=1.-.62*seam;
    color*=1.-.16*(1.-smoothstep(.0,.06,c.edge))*(1.-c.fresh);
    let grain=stone_noise(q,1300.);
    let core=own*(1.02+.34*(grain-.5));
    color=mix(color,core,.85*c.fresh);
    relief+=c.fresh*(.020*stone_noise(q,420.)+.010*grain);
    return Finish(color,relief,rock.tilt*.15,mix(rock.rough,.92,c.fresh),0.);
}

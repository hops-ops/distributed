// 25 contact points for each of 33 blade positions. The same
// displacements apply to both panes and the spring arms above them.
@group(1) @binding(3) var<storage,read> sweep:array<vec4<f32>>;

fn poweredWipers(st:AirframeState,wet:f32)->f32{
    return smoothstep(.027,.21,wet)*smoothstep(.08,.57,st.engine.z)*(1.-flight.clock.y);
}
fn wiperPhase()->f32{return flight.clock.x*4.952;}
fn bladeMotion(p:vec3<f32>,station:f32,st:AirframeState)->vec3<f32>{
    let wet=rainAt(st.site.xz*vec2(1.,-1.));
    let fraction=poweredWipers(st,wet)*16.*(1.-cos(wiperPhase()));
    let row=min(31u,u32(fraction));
    let a=row*25u+u32(station)-1u;
    let delta=mix(sweep[a].xyz,sweep[a+25u].xyz,fraction-f32(row));
    return p+delta*vec3(1.,1.,sign(p.z));
}

// Inverse of aviation::wiper::contact. Each patch of glass remembers
// the most recent outward OR return stroke without a history texture.
fn residual(uv:vec2<f32>,power:f32)->f32{
    if power<.001 || uv.x<1.25 {return 1.;}
    let q=vec2((2.43-uv.x)*1.47,(abs(uv.y)-.92)*.56);
    let r=length(q);
    let angle=atan2(q.y,max(.00001,q.x));
    let reach=clamp((.495-angle)/1.135,0.,power)/power;
    let phase=acos(1.-2.*reach);
    let elapsed=fract((vec2(phase,-phase)+wiperPhase())/TAU_F);
    let refill=smoothstep(.026,.569,min(elapsed.x,elapsed.y));
    let arc=smoothstep(.153,.165,r)*(1.-smoothstep(.773,.784,r))
        *smoothstep(.495-power*1.135-.008,.495-power*1.135+.011,angle)
        *(1.-smoothstep(.49,.507,angle));
    return 1.-arc*min(1.,power*4.)*(.96-.73*refill);
}

// An impact sticks briefly, then runs in the local airflow. A bright,
// narrow rim and a darker inverted horizon form a tiny spherical lens.
fn beads(q:vec2<f32>,clock:f32,wind:f32,aa:f32)->vec2<f32>{
    let cell=floor(q);
    let cycle=spark(cell)+clock*(.63+.82*spark(cell.yx+61.));
    let phase=fract(cycle);
    let seed=cell+fract(floor(cycle)*.38197)*317.;
    let rnd=spark(seed-31.);
    let growth=smoothstep(.0,.083,phase)*(1.-smoothstep(.67,.99,phase));
    let drift=mix(-.329,.374,wind)*(.3+.69*rnd);
    let centre=vec2(.5,.5-.42*drift)+(vec2(spark(seed),spark(seed-3.91))-.5)*vec2(.626,.473);
    let off=fract(q)-centre;
    let d=off-vec2(.027*sin(cell.y*11.+phase*8.),drift*phase*phase);
    let radius=.036+.116*spark(seed.yx+39.);
    let lens=vec2(d.x,d.y*(1.-.456*phase))/radius;
    let edge=length(lens);
    let ribbon=stripe(d.x,radius*.31,aa)*step(0.,-d.y*drift)
        *step(0.,off.y*drift)*smoothstep(.36,.79,phase);
    let alpha=growth*mix(.23,1.,smoothstep(.092,.31,rnd))
        *max(stripe(edge,.93,max(.096,aa/radius)),.367*ribbon);
    let highlight=exp(-8.*dot(lens-vec2(.18,.555),lens-vec2(.18,.555)));
    let rim=smoothstep(.631,.99,edge);
    let shade=.088+.74*smoothstep(-.24,.96,lens.y)+.281*rim+1.26*highlight;
    return vec2(alpha*shade,alpha);
}

fn glazing(dry:vec4<f32>,s:VertexOut,st:AirframeState,heli:bool,aa:f32)->vec4<f32>{
    if flight.track.w<.001 || aa>.027 {return dry;}
    let wet=rainAt(st.site.xz*vec2(1.,-1.));
    let blade=select(1.,residual(s.uv1,poweredWipers(st,wet)),heli);
    let film=wet*blade;
    let speed=smoothstep(3.,37.,st.flow.z);
    let time=clockTime()*(.635+1.07*speed);
    // Use the shell coordinates on both fixed and opening glass. Drops
    // stay locked to the canopy as the pilot changes heading or view.
    let q=vec2(s.uv1.y*select(.557,.644,heli),-s.uv1.x*1.392);
    let field=q+vec2(.022,.029)*vec2(value2(q*9.),value2(q*9.+173.));
    let large=beads(turn2(field,.119)*27.,time,speed,aa*22.);
    let fine=beads(turn2(field,-.267)*67.+vec2(3.1,91.),time*.462,speed,aa*49.);
    let sum=large+.665*fine*(1.-smoothstep(.001,.004,aa));
    let coverage=film*(1.-smoothstep(.0023,.012,aa));
    let opacity=min(.876,sum.y*.842)*coverage;
    let tint=vec3(.84,.928,1.131)*mix(flight.light.yzw,vec3(1.),.309)*sum.x/max(.01,sum.y);
    let alpha=opacity+dry.a*(1.-opacity);
    let color=dry.rgb*dry.a*(1.-opacity)+tint*opacity;
    return vec4(color/max(.001,alpha),alpha);
}

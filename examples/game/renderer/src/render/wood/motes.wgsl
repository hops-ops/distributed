// Fireflies after dark, and by day whatever drifts through a sunbeam: every
// `ROAM` metres the same swarm, and the one nearest the eye of each. A card is
// anchored at three random numbers.
const ROAM=20.;
fn mote_reach(away:f32)->vec2<f32>{
    // It never gets smaller than a pixel, only dimmer.
    let size=max(.011,away*.0011);
    return vec2(size,select(.3,3.*size,climate.sun.w>.5));
}
fn deform(r:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let t=climate.field.x;
    let phase=6.2832*r.zxy;
    let slow=.11+.12*r.z;
    let eye=u.camera.xyz;
    let q=r.xz*ROAM+2.1*vec2(sin(t*slow+phase.x),cos(t*slow*.8+phase.y))+.5*vec2(sin(t*.9+phase.z),0.);
    let at=vec3(q.x,.45+4.4*r.y*r.y+.5*sin(t*.5+phase.y),q.y)
        +vec3(1.,0.,1.)*round((eye-vec3(q.x,0.,q.y))/ROAM)*ROAM;
    let wide=mote_reach(distance(at,eye)).y;
    return at+wide*(camera_right()*uv.x+camera_up()*(2.*uv.y-1.));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let day=climate.sun.w;
    let at=s.position-u.camera.xyz;
    let reach=mote_reach(length(at));
    let miss=reach.y*length(vec2(s.uv.x,2.*s.uv.y-1.));
    if miss>reach.y {discard;}
    let edge=smoothstep(ROAM*.5,ROAM*.35,max(abs(at.x),abs(at.z)))*smoothstep(.8,1.6,length(at))*wooded(s.position);
    if edge<=0. {discard;}
    let spark=exp(-miss*miss/(reach.x*reach.x));
    let dim=.000121/(reach.x*reach.x);
    if day>.5 {return vec4(edge*spark*dim*sunbeam(s.position)*vec3(1.,.93,.66)*(2.*day-1.),1.);}
    let lit=smoothstep(-.1,.9,sin(climate.field.x*(.5+.6*s.color.r)+6.2832*s.color.g));
    let halo=.0018/(miss*miss+.004)*smoothstep(.3,.14,miss);
    return vec4(edge*lit*(1.-2.*day)*(vec3(.95,1.,.35)*spark*min(1.,3.*dim)+vec3(.55,.75,.12)*halo),1.);
}

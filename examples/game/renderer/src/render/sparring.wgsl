// Studio tatami and a recessed wall of translucent daylight panels.
// All marks are in scene metres. Shadow anchors arrive after the pose solve.
fn paint(d:f32,width:f32,aa:f32)->f32{
    return 1.-smoothstep(width,width+aa,abs(d));
}
fn transform_output(value:vec4<f32>)->vec4<f32>{
    let p=fragment_surface.position;
    let screen=fragment_surface.clip.xy;
    let grain=fract(52.9829189*fract(dot(floor(screen),vec2(.06711056,.00583715))))-.5;
    let r=length(p.xz);
    let aa=max(.001,fwidth(r));
    let grid=max(vec2(.001),fwidth(p.xz));
    let q=abs(fract(p.xz*.5+.5)-.5)*2.;
    let seam=paint(q.x,.0028,grid.x)+paint(q.y,.0028,grid.y);
    let az=atan2(p.z,p.x);
    let wallAA=max(.001,fwidth(p.x));
    let panel=abs(fract((p.x+.9)/1.8)-.5)*1.8;
    var c=vec3(.018,.036,.046);
    let window=vec3(.23,.45,.48);
    let shade=exp(-.078*p.x*p.x);
    let up=exp(-.82*abs(p.y-2.));
    c+=vec3(.041,.132,.148)*shade*up;
    c+=window*exp(-.4*(p.y-2.6)*(p.y-2.6))*(.2+shade*.8)*.19;
    let high=smoothstep(.87,.91,p.y)*(1.-smoothstep(3.1,3.14,p.y));
    let slit=1.-smoothstep(.842,.865,panel);
    c+=vec3(.14,.34,.36)*(.18+.46*shade)*high*slit*(.48+.22*p.y);
    c*=1.-high*(.68*paint(panel-.87,.024,wallAA)+.11*paint(fract(p.x*3.)-.5,.018,wallAA));
    c*=1.-.28*paint(p.y-1.89,.018,.013);
    c+=vec3(.92,.82,.54)*paint(p.y-.87,.009,.012)*slit*0.68;
    c+=vec3(.22,.15,.07)*exp(-14.*abs(p.y-.87))*slit;
    c+=vec3(.08,.19,.19)*paint(p.y-.16,.01,.011)*.65;
    c*=.48+.52*smoothstep(.01,.35,p.y);
    if p.y<.0001 {
        let pool=exp(-.097*p.x*p.x-.13*p.z*p.z);
        c=vec3(.026,.055,.062)+vec3(.085,.167,.164)*pool;
        c+=vec3(.021,.042,.043)*exp(-.7*(p.z+2.3)*(p.z+2.3));
        c*=1.-.28*seam;
        let inner=paint(r-.62,.009,aa);
        let border=paint(r-2.93,.027,aa)+paint(r-3.02,.006,aa);
        let scale=paint(sin(az*54.),.095,.17)*paint(r-2.84,.032,aa);
        let tape=paint(p.z,.015,grid.y)*paint(abs(p.x)-.86,.162,grid.x);
        c+=vec3(.31,.34,.26)*(.45*inner+.63*border+.39*scale+.66*tape);
        let center=paint(p.x,.007,grid.x)*paint(p.z,.072,grid.y)+paint(p.z,.007,grid.y)*paint(p.x,.072,grid.x);
        c+=vec3(.64,.51,.26)*center;
        for (var i=0;i<6;i++) {
            let b=u.custom[i];
            let d=p.xz-b.xy;
            if i<2 {
                let body=d*vec2(.82,1.21);
                let h=clamp(b.z,0.,1.3);
                c*=1.-(.73-.32*h)*exp(-dot(body,body)*(3.+h));
            }else{
                let heel=d*vec2(.68,1.22);
                c*=1.-.83*exp(-dot(heel,heel)*55.-13.*max(0.,b.z));
            }
        }
    }
    return vec4(c+.015*grain,1.);
}

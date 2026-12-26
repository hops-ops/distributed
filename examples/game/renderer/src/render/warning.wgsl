// One fixed draped mesh per wind-up. The inset front follows the replicated
// wind-up fraction. The edge remains at the physical damage radius.
fn deform(p:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let progress=clamp(u.custom[0].x,0.,1.);
    let r=length(s.uv);
    let aa=clamp(fwidth(r)*.76,.002,.046);
    let arc=atan2(s.uv.y,s.uv.x);
    let teeth=abs(fract(arc*1.9098593+.5)-.5);
    let outside=smoothstep(.966-aa,.966+aa,r);
    let marks=smoothstep(.86,.956,r)*(1.-smoothstep(.038,.088,teeth));
    let inner=1.-smoothstep(.008,.017+aa,abs(r-.901));
    let charged=smoothstep(.73,1.,progress);
    let front=1.-smoothstep(.005,.024+aa,abs(r-progress));
    let wash=(1.-smoothstep(progress-aa,progress+aa,r))*(.061+charged*.115);
    let glow=exp(-17.*abs(progress-r));
    let ink=max(.27*inner,max(outside,marks));
    let tint=mix(vec3(.82,.025,.023),vec3(1.,.2,.05),glow);
    let color=mix(tint,vec3(1.0,.65,.24),front*(.59+charged*.37)+.21*marks);
    let contact=smoothstep(.37,.63,s.color.r);
    return vec4(color,contact*clamp(.076+.23*r*r*r+wash+.16*glow+.51*front+.67*ink,.05,.96));
}

// The two edges of the strap have rolled piping in the mesh. Between
// them, indent two rows of saddle stitching into the pebbled leather.
fn band_color(c:vec3<f32>,around:f32,t:f32,width:f32)->vec3<f32>{
    let u=around+.5;
    let p=vec2(u*421.,t*29.);
    let leather=comb(p)+.5*comb(p*2.54);
    let mark=abs(t-.5);
    let groove=1.-smoothstep(.012,.05,abs(mark-.318));
    let x=fract(u*94.)-.5;
    let line=length(vec2(.21*max(abs(x)-.235,0.),mark-.318-.019*x));
    let near=1.-smoothstep(.0015,.009,width);
    let stitch=near*(1.-smoothstep(.009,.026,line));
    let scuff=smoothstep(.29,.49,mark);
    let oiled=c*(.93+.32*near*leather-.48*groove+.63*scuff);
    fibre_height+=near*(.00031*leather-.00071*groove)+.0012*stitch;
    return mix(oiled,vec3(.67,.472,.234),stitch*.91);
}

// Signed distances in the enamel face. A paw, a crescent and star,
// and two peaks. The bevel and the lit inlay use the same outline.
fn insignia(q:vec2<f32>,kind:f32)->f32{
    let p=vec2(abs(q.x),q.y);
    if kind==3. {
        let pad=length(vec2(p.x,max(0.,p.y+.286)))-.312;
        let heel=length(p-vec2(.19,-.37))-.195;
        let sole=max(pad,-.366-p.y);
        let inner=length((p-vec2(.186,.388))*vec2(1.,.76))-.142;
        let outer=length((p-vec2(.49,.172))*vec2(1.,.84))-.124;
        return min(min(heel,sole),min(inner,outer));
    }
    if kind==4. {
        let moon=max(length(q+vec2(.069,.0))-.631,.536-length(q-vec2(.182,.188)));
        let r=abs(q-vec2(.284,.244));
        let star=min(r.x+.292*r.y,r.y+.292*r.x)+.28*max(r.x,r.y)-.172;
        return min(moon,star);
    }
    let hills=abs(abs(p.x-.211)*1.47+p.y-.313)-.132;
    return max(hills,-.36-p.y);
}

var<private> inlay:f32;
fn enamel(c:vec3<f32>,around:f32,t:f32,footprint:f32)->vec3<f32>{
    let a=6.283185*(around+.5);
    let edge=insignia(vec2(sin(a),cos(a))*t,u.custom[0].x);
    let aa=clamp(footprint*24.,.016,.21);
    let d=min(edge,abs(t-.91)-.035);
    inlay=1.-smoothstep(-aa,aa,d);
    fibre_height=.00112*(1.-smoothstep(-.088,.049,d));
    let shade=1.-.59*(1.-smoothstep(.02,.131,d));
    return mix(c*shade,vec3(.916,.6,.207),inlay);
}

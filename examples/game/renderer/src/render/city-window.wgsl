// The colour and depth passes must agree about the opening. An exterior
// face carries the glazing bars. The opposite face is a clear reveal.
fn city_line(d:f32,width:f32,aa:f32)->f32 {
    return 1.-smoothstep(width-aa,width+aa,abs(d));
}

struct CitySash {
    p:vec2<f32>,
    r:f32,
    cut:f32,
    frame:f32,
}

fn city_chart(face:vec2<f32>,role:i32)->vec2<f32> {
    return vec2(abs(face.x),face.y-128.-2.*f32(role));
}

fn city_sash(chart:vec2<f32>,role:i32,aa:f32)->CitySash {
    let uv=vec2((chart.x%2.)-.5,chart.y);
    let shop=role==1;
    let hall=role==2;
    let w=select(select(.265,.305,hall),.405,shop);
    let sill=select(select(.245,.16,hall),.23,shop);
    let top=select(select(.818,.89,hall),.85,shop);
    let p=vec2(uv.x,(uv.y-sill)/(top-sill));
    let r=abs(p.x)/w;
    let arch=hall || (!shop && chart.x>=256.);
    let radius=select(0.,w,arch);
    let arc=length(vec2(p.x,max(0.,p.y-(1.-radius))))-w;
    let straight=max(abs(p.x)-w,(p.y-1.)*.7);
    let cut=max(-p.y*.7,select(straight,arc,arch));
    let xbars=select(select(2.,4.,hall),5.,shop);
    let bars=city_line(fract((p.x/w+.999)*.5*xbars+.5)-.5,.041,aa*xbars);
    let horiz=city_line(fract(p.y*select(3.,5.,hall)+.5)-.5,.038,aa*5.);
    let frame=max(max(bars,horiz),city_line(cut,.021,aa));
    return CitySash(p,r,cut,frame);
}

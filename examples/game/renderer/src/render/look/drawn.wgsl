// The rendered scene drawn again, as a brush painting or in neon. Outlines
// come from the depth buffer: over any flat surface the reciprocal of depth is
// linear on the screen, so its second difference is zero except where the
// shape breaks.
struct Look {
    room: vec4<f32>,  // middle XZ of the hero's drawn room, kind (0 ink, 1 neon), how far it has spread
    heart: vec4<f32>, // XYZ it spreads from,
    sills: vec4<f32>, // height of the west, east, north and south doorway
};
@group(1) @binding(1) var<uniform> look: Look;
const NEON_WARM=vec3(1.,.07,.52);
const NEON_COOL=vec3(.04,.78,1.);
// Metres from a point in the plane of a gateway to its jambs or round top.
fn opening(q:vec2<f32>)->f32{return 2.5-length(vec2(q.x,max(q.y-3.9,0.)));}

var<private> front:f32; // nothing nearer than this is drawn again
fn beyond(at:vec2<f32>)->f32{return 1./max(viewport_read_depth(at),front);}
fn luma(c:vec3<f32>)->f32{return dot(c,vec3(.2126,.7152,.0722));}
// Strength of the outline through a point, and of a change of tone there.
fn outline(at:vec2<f32>,reach:vec2<f32>)->vec2<f32>{
    let here=beyond(at);
    let tone=luma(viewport_read_color(at));
    var line=0.;
    var turn=0.;
    for(var i=0;i<4;i++){
        let a=.3927+.7854*f32(i);
        let o=vec2(cos(a),sin(a))*reach;
        line=max(line,abs(beyond(at+o)+beyond(at-o)-2.*here)/here);
        turn=max(turn,abs(luma(viewport_read_color(at+o))-luma(viewport_read_color(at-o))));
    }
    return vec2(line,turn/(tone+.06));
}

fn painting(at:vec2<f32>,q:vec2<f32>,ray:vec3<f32>,pixel:vec2<f32>)->vec3<f32>{
    // The hand is never steady, so the whole drawing is taken a little off.
    let boil=floor(climate.field.x*5.)*7.3;
    let hand=(vec2(veil_noise(q*4.+boil),veil_noise(q*4.+boil+40.))-.5)*pixel*7.;
    let press=veil_noise(q*vec2(1.7,2.3)+11.);
    let far=1./beyond(at);
    let open=smoothstep(260.,420.,far); // nothing but sky and distant hills
    let edge=outline(at+hand,pixel*mix(1.3,3.8,press));
    // Pale, wide washes: the tone is taken over a brush's width.
    var tone=0.;
    for(var i=0;i<6;i++){
        let a=1.0472*f32(i)+press*6.;
        tone+=luma(viewport_read_color(at+hand+vec2(cos(a),sin(a))*pixel*6.))/6.;
    }
    let day=climate.sun.w;
    let light=max(.03,.82*luma(climate.haze.rgb)); // the lower sky is bare paper
    let dark=1.-tone/(tone+light);
    let fiber=veil_noise(q*vec2(150.,24.))*.5+veil_noise(q*vec2(24.,170.))*.5;
    let pooled=dark*4.+.8*(veil_noise(q*3.1+5.)-.5)+.5*(fiber-.5);
    let step_=floor(pooled);
    let wash=(step_+smoothstep(.35,.65,pooled-step_))*.25;
    let mist=exp(-far*.020);
    let dry=smoothstep(.16,.52,fiber+.55*press);
    let contour=smoothstep(.010,.055,edge.x)*mix(.55,1.,dry)*(.45+.55*mist);
    let hatch=smoothstep(.30,.95,edge.y)*.55*mist*dry;
    // Distance thins the ink; the hills beyond it all are one pale wash.
    let near=pow(clamp(wash,0.,1.),2.)*mix(.16,.92,mist);
    let hills=.60*smoothstep(.86,.34,tone/light+.16*(fiber-.5))+.30*smoothstep(.08,.35,edge.y)*dry;
    let ink=mix(max(near,max(contour,hatch)),hills,open);
    let paper=vec3(.93,.80,.60)*(.86+.20*fiber)*(.90+.22*veil_noise(q*1.3));
    let toward=dot(ray,climate.sun.xyz);
    let disc=smoothstep(.9972,.9976,toward+.0004*(veil_noise(q*9.)-.5))*open;
    // Fire and hot metal are the one other pigment.
    let seen=viewport_read_color(at+hand);
    let hot=smoothstep(.62,.80,(seen.r-seen.b)/max(seen.r,.01))*smoothstep(.78,.95,seen.r);
    let red=max(disc,hot*(1.-.6*contour));
    let stained=paper*pow(vec3(.030,.032,.040),vec3(pow(ink,1.5)));
    let c=mix(stained,vec3(.70,.075,.030)*(.75+.35*fiber),red);
    return c*mix(.26,1.,day);
}

// Lines of a lattice in metres that keep their width on the screen.
fn lattice(p:vec2<f32>,wide:f32)->f32{
    let d=abs(fract(p-.5)-.5);
    return max(smoothstep(wide,wide*.25,d.x),smoothstep(wide,wide*.25,d.y))*smoothstep(.5,.12,wide);
}
fn neon(at:vec2<f32>,place:vec3<f32>,ray:vec3<f32>,pixel:vec2<f32>,heart:vec2<f32>)->vec3<f32>{
    let far=1./beyond(at);
    let open=smoothstep(260.,420.,far);
    let edge=outline(at,pixel*1.5);
    let glow=outline(at,pixel*5.).x;
    // The surface behind the sheet, and its slope from two neighbours.
    let here=place*far/front;
    let world=u.camera.xyz+here;
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let span=2.*pixel/vec2(u.projection[0][0],u.projection[1][1]);
    let dx=(place/front+right*span.x)/beyond(at+vec2(pixel.x,0.))-here;
    let dy=(place/front-up*span.y)/beyond(at+vec2(0.,pixel.y))-here;
    let n=normalize(cross(dy,dx)+vec3(0.,1.e-7,0.));
    let flat_=smoothstep(.55,.85,abs(n.y));
    let wide=.012+far*span.y*1.1;
    let floor_=lattice(world.xz*.5,wide*.5)*flat_;
    let wall=lattice(vec2(0.5,world.y*2.),wide*2.)*(1.-flat_);
    // A pulse runs out over the ground.
    let away=length(world.xz-heart);
    let pulse=pow(.5+.5*sin(away*.55-climate.field.x*2.4),14.);
    let hue=clamp(.5+.5*sin(away*.13+world.y*.55+1.2),0.,1.);
    let tube=mix(NEON_WARM,NEON_COOL,hue);
    let mist=exp(-far*.013);
    var c=vec3(.010,.008,.026)+viewport_read_color(at)*vec3(.05,.045,.10);
    c+=tube*(smoothstep(.03,.14,edge.x)*2.1+smoothstep(.03,.5,glow)*.30)*mist;
    c+=tube.zxy*(floor_*(.30+1.8*pulse)+wall*.10)*mist*mist;
    c+=tube*smoothstep(.5,1.6,edge.y)*.22*mist;
    let dusk=mix(vec3(.62,.05,.40),vec3(.020,.012,.075),smoothstep(-.02,.34,ray.y));
    let hills=smoothstep(.10,.45,edge.y);
    return mix(c,dusk*.55+vec3(.05,.62,.9)*hills*.8,open);
}

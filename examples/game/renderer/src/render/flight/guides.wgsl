// Each lens has a narrow angular cutoff. Colour follows the eye, so
// the same lights work from the seat, on foot and in the pursuit view.
// A small bloom compensates for subpixel housings over the channel.
// At dusk expose the bulb's halo on a view-facing card. Keep the
// centre on the real lamp and its size at least one pixel on final.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if uv.x<40. {return p;}
    let eye=u.camera.xyz-p;
    let range=length(eye);
    let lighthouse=uv.x==45.;
    if uv.x==46. {return select(vec3(0.),p,flight.light.x>.001 && range<142.);}
    if flight.light.x<.001 || range>2600. {return p;}
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let lamp=select(.654,1.41,uv.x>=43.);
    let size=select(lamp+.0064*range,8.+.009*range,lighthouse);
    let bias=select(select(.086,.205,uv.x==43.),1.96,lighthouse);
    return p+(right*sign(n.x)+up*sign(n.y))*size+eye*(bias/max(range,.1));
}
fn nightLamp(s:VertexOut)->vec4<f32>{
    let tag=s.uv.x;
    let q=s.uv1;
    let r=dot(q,q);
    let delta=u.camera.xyz-s.position;
    let range=length(delta);
    if tag==46. {
        let pool=.219*exp(-r*8.3)+.047*exp(-r*2.99);
        return vec4(s.color.rgb,pool*flight.light.x*(1.-smoothstep(76.,139.,range)));
    }
    let beacon=tag==43.;
    let tower=tag==45.;
    let profile=select(1.,.69,tag==42.);
    let pulse=pow(.5+.5*cos(flight.clock.x*4.6+1.7),21.);
    let sweep=vec2(cos(flight.clock.x*.86),sin(flight.clock.x*.86));
    let facing=max(0.,dot(normalize(delta.xz+vec2(.0001)),sweep));
    let source=select(1.,.106+1.48*pulse,beacon);
    let power=select(source,.26+1.52*pow(facing,42.),tower);
    let strength=mix(power,1.,flight.clock.y)*flight.light.x;
    let lens=exp(-r*84.*profile);
    let halo=exp(-r*6.);
    let star=exp(-abs(q.x)*3.9-abs(q.y)*37.);
    let wet=rainDepth(-delta/max(range,.001),range);
    let fade=(1.-smoothstep(1110.,2510.,range))*exp(-wet*.00127);
    let emission=1.29*lens+.251*halo+.246*star;
    let tint=mix(s.color.rgb,vec3(1.),lens*.369);
    return vec4(tint,min(.986,strength*fade*emission));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let unit=s.uv.x;
    if unit>39. {return nightLamp(s);}
    let stopBar=unit>3.5;
    let forward=s.local_normal.xz;
    let across=vec2(forward.y,-forward.x);
    let plane=s.uv1*2.;
    let lamp=s.position-vec3(across.x*plane.x,plane.y,across.y*plane.x);
    let eye=u.camera.xyz-lamp;
    let range=length(eye);
    let along=dot(eye.xz,forward);
    let face=select(along,abs(along),stopBar)/max(.01,range);
    if face<.62 || range>1200. {discard;}
    let red=vec3(1.,.064,.018);
    let threshold=select(red,vec3(.087,1.,.532),along>0.);
    // The game's 350–540 m strips are scaled to its powered approach
    // and automatic flare. On slope the two outboard lights are white.
    let angle=eye.y/max(.1,along);
    let level=.204+(.037*(1.5-unit));
    let slope=mix(red,vec3(1.,.959,.844),smoothstep(level-.007,level+.007,angle));
    let tint=select(slope,threshold,stopBar);
    let radius=min(1.21,.222+.0032*range)*select(1.,.51,stopBar)*(1.+.378*flight.light.x);
    let uv=plane*vec2(.842,1.18)/radius;
    let core=exp(-dot(uv,uv)*3.);
    let ray=exp(-abs(uv.y)*12.-abs(uv.x)*1.6);
    let flare=exp(-dot(uv,uv)*.47);
    let strength=clamp(1.3*core+.25*ray+.32*flare,0.,1.);
    let coverage=smoothstep(.62,.93,face)*(1.-smoothstep(760.,1200.,range));
    let edge=1.-smoothstep(1.56,1.94,max(abs(plane.x),abs(plane.y)));
    return vec4(tint+vec3(.261,.194,.146)*core*core,strength*coverage*edge);
}

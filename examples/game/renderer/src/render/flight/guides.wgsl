// Each lens has a narrow angular cutoff. Colour follows the eye, so
// the same lights work from the seat, on foot and in the pursuit view.
// A small bloom compensates for subpixel housings over the channel.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let unit=s.uv.x;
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
    let radius=min(1.21,.222+.0032*range)*select(1.,.51,stopBar);
    let uv=plane*vec2(.842,1.18)/radius;
    let core=exp(-dot(uv,uv)*3.);
    let ray=exp(-abs(uv.y)*12.-abs(uv.x)*1.6);
    let flare=exp(-dot(uv,uv)*.47);
    let strength=clamp(1.3*core+.25*ray+.32*flare,0.,1.);
    let coverage=smoothstep(.62,.93,face)*(1.-smoothstep(760.,1200.,range));
    let edge=1.-smoothstep(1.56,1.94,max(abs(plane.x),abs(plane.y)));
    return vec4(tint+vec3(.261,.194,.146)*core*core,strength*coverage*edge);
}

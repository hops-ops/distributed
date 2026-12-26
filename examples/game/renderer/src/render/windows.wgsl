// Intersect a view ray with the side, ceiling and rear wall of a shallow
// room in opening coordinates. The recess and drapery sit at different
// depths. Timber masks them using the ordinary opaque mesh and depth test.
fn window_light(s:VertexOut,eye:vec3<f32>,normal:vec3<f32>,wet:f32)->vec3<f32>{
    let tangent=vec3(normal.z,0.,-normal.x);
    let incidence=clamp(dot(eye,normal),.06,1.);
    let aspect=clamp(-s.uv1.x,.35,3.6);
    let d=-vec2(dot(eye,tangent)*aspect,eye.y)/incidence;
    let tile=floor((s.uv.x+.25)*.5);
    let pane=s.uv-vec2(tile*2.,0.);
    let p=pane-vec2(.5);
    let aa=window_pixel;
    let room=vec2(.87,.79);
    let travel=(room-sign(d)*p)/max(abs(d),vec2(.001));
    let depth=min(.98,min(travel.x,travel.y));
    let wall=p+d*depth;
    let trim=1.-smoothstep(.13-aa,.13+aa,abs(wall.y+.55));
    let upright=1.-smoothstep(.021,.029+aa,abs(abs(wall.x)-.57));
    let return_wall=smoothstep(.02,.28,1.-depth);
    let beam=clamp(trim+upright,.0,1.)*(1.-return_wall);
    let seed=dot(s.uv2,vec2(1.72,2.45))+dot(normal.xz,vec2(.9,-1.91))+tile*1.313;
    let site=dot(s.local_position.xz,tangent.xz);
    let center=vec2(.47*sin(site*1.09+seed),.08+.22*cos(seed*1.72));
    let dist=wall-center;
    let pool=exp(-dot(dist*vec2(1.4,3.3),dist));
    let daylight=climate.sun.w;
    let dusk=1.-smoothstep(.10,.77,daylight);
    let pigment=pow(max(s.color.rgb,vec3(.025)),vec3(.78));
    let lit=vec3(1.,.76,.54)*(.67+1.02*dusk)*(.86+.14*sin(seed+site*.94));
    let inside=(.47+.62*pool)*(1.-.48*beam)*(1.-.54*return_wall);
    var light=pigment*(.16+lit*inside);
    // Soft folded linen hangs a little way behind the sash. Mip the
    // narrow folds out at distance while retaining the opening silhouette.
    let cloth=p+d*.09;
    let edge=abs(cloth.x)-(.37+.07*cloth.y-.048*cos(5.*cloth.y));
    let folds=.59+.25*cos(cloth.x*95.-cloth.y*1.3+seed)*(1.-smoothstep(.016,.055,aa));
    let curtain=smoothstep(-.015-aa,.015+aa,edge);
    light=mix(light,pigment*(.065+lit*folds*.50),curtain);
    let reveal=abs(p+d*.028);
    let rim=smoothstep(.40-aa,.5+aa,max(reveal.x,reveal.y));
    light*=1.-.52*rim;
    // A smooth dielectric film reflects the opposite skyline. The
    // grazing angle and local rain control how much of it masks the room.
    let r=reflect(-eye,normal);
    let horizon=smoothstep(-.06-aa,.16+aa,r.y);
    let sky=mix(vec3(.095,.109,.081),climate.haze.rgb*(1.26+max(0.,r.y)),horizon);
    let beam_glint=pow(max(0.,dot(r,climate.sun.xyz)),90.)*climate.solar.w;
    let reflection=sky*(.15+daylight)+climate.solar.rgb*beam_glint;
    let fresnel=.08+.83*pow(1.-incidence,5.);
    var glass=mix(light,reflection,clamp(fresnel+.12*wet+.21*daylight*horizon,.04,.93));
    // Pinned drops disappear below their projected size. Use the
    // window's own chart so the menisci stay fixed through room changes.
    if wet>.02 && aa<.024 {
        let grid=pane*vec2(11.,11.*aspect);
        let jitter=magma_hash(floor(grid)+vec2(seed));
        let q=(fract(grid)-.2-.6*jitter)*vec2(1.,.74);
        let radius=.038+.09*jitter.x;
        let edge=clamp(aa*4.,.018,.11);
        let cap=1.-smoothstep(radius-edge,radius+edge,length(q));
        let lens=clamp(.76+.45*q.y/radius,.48,1.04);
        let glint=smoothstep(.84,1.06,lens)*(.18+.42*daylight);
        let admit=smoothstep(jitter.y-.09,jitter.y+.09,wet*.73);
        glass=mix(glass,glass*lens+vec3(.78,.9,1.)*glint,
            cap*admit*(1.-smoothstep(.008,.024,aa)));
    }
    return glass;
}

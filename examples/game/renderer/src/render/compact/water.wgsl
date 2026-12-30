// The mesh is displaced by the same waves, run-up, impacts, river
// stage and hulls as the detailed water. Read its actual depth and
// let alpha blending show the bed without a viewport readback.
fn shade(s:VertexOut,base:vec4f)->vec4f {
    let uv=s.uv;
    let p=uv*40.;
    let history=shore_sample(uv);
    let local=s.uv1.x;
    let depth=max(s.color.r+s.position.y-climate.ground.w,history.z*(1.-local));
    let hull=sea_hulls(s.position.xz);
    if s.color.r <= -.38 || depth<=0. || hull.exclusion==1. {return vec4f(0.);}
    let ice=smoothstep(.04,.85,history.w)*mix(1.,smoothstep(.015,.035,depth),local);
    let t=contact_grid[0].x;
    let rush=s.uv1.y*smoothstep(.003,.08,depth);
    let eddy=inlet(uv,t,rush);
    let contact=sea_contacts(p);
    let slope=sea_band(p,1u).shading.xy+sea_band(p,2u).shading.xy+contact.yz+.082*eddy.xy;
    let normal=normalize(vec3f(-slope.x,1.,-slope.y));
    let eye=normalize(u.camera.xyz-s.position);
    let ray=reflect(-eye,normal);
    let day=climate.sun.w;
    let path=depth/max(.23,abs(eye.y));
    let salinity=s.color.g;
    let clear=mix(vec3f(.18,.37,.32),vec3f(.09,.47,.53),salinity);
    let deep=mix(vec3f(.039,.17,.19),vec3f(.024,.13,.22),salinity);
    let light=.21+.79*day;
    var color=mix(clear,deep,1.-exp(-.72*path))*light;
    color=mix(color,vec3f(.36,.28,.15)*light,min(.66,.55*contact.w));
    let reflection=pow(1.-saturate(abs(dot(eye,normal))),4.);
    let sky=mix(climate.haze.rgb,vec3f(.24,.48,.72)*light,smoothstep(.0,.71,ray.y));
    let flash=pow(max(0.,dot(ray,climate.sun.xyz)),73.)*climate.solar.rgb*climate.solar.w;
    let foam=(1.-smoothstep(.015,.135,depth))*(.21+.39*salinity)
        +.51*eddy.z;
    color=mix(color,sky,.16+.75*reflection)+flash+foam*light;
    color=mix(color,vec3f(.63,.81,.88)*light,ice*.94);
    let fog=smoothstep(climate.fog.x,climate.fog.y,-s.view_position.z);
    let film=max(ice,mix(.39,.96,1.-exp(-.93*path))+reflection*.31);
    let opacity=saturate(film)*smoothstep(.0,.046,depth)*(1.-hull.exclusion);
    return vec4f(mix(color,climate.land.rgb,fog),opacity*ground_present(s.position)*base.a);
}

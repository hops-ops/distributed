// The CPU survey encodes an azimuthal tangent, up component, exposure
// and normalized distance. Neighbouring samples wrap around north.
fn spur(i:vec2<i32>)->vec4<f32>{
    let x=(i.x+RIDGE_SIZE.x)%RIDGE_SIZE.x;
    let y=clamp(i.y,0,RIDGE_SIZE.y-1);
    return unpack4x8unorm(ridge_map[u32(x+y*RIDGE_SIZE.x)]);
}

fn ranges(ray:vec3<f32>,background:vec3<f32>)->vec3<f32>{
    let flat=length(ray.xz);
    if ray.y<=0. || ray.y>=RIDGE_TOP*flat {return background;}
    let direction=ray.xz/flat;
    let slope=ray.y/flat;
    let uv=vec2(atan2(direction.x,-direction.y)*.159154943+.5,slope/RIDGE_TOP);
    let coord=uv*vec2<f32>(RIDGE_SIZE)-.5;
    let i=vec2<i32>(floor(coord));
    let f=fract(coord);
    let a=spur(i);
    let b=spur(i+vec2(1,0));
    let c=spur(i+vec2(0,1));
    let d=spur(i+vec2(1,1));
    let spectrum=vec4(a.w,b.w,c.w,d.w);
    let weights=vec4(1.-f.x,f.x,1.-f.x,f.x)*vec4(1.-f.y,1.-f.y,f.y,f.y);
    let coverage=dot(weights,step(vec4(.01),spectrum));
    if coverage<.001{return background;}
    let field=mix(mix(a,b,f.x),mix(c,d,f.x),f.y)/coverage;
    let tangent=2.*field.x-1.;
    let up=field.y;
    let across=vec2(-direction.y,direction.x);
    let face=across*tangent-direction*sqrt(max(0.,1.-tangent*tangent-up*up));
    let normal=normalize(vec3(face.x,up,face.y));
    let r=field.w;
    let alt=slope*r;
    let rock=field.z;
    let sun=climate.sun.xyz;
    let dusk=climate.air.w;
    let clouds=climate.air.x;
    let night=climate.moon.w;
    let light=max(0.,dot(normal,sun));
    let moon=max(0.,dot(normal,climate.moon.xyz));
    let snow_line=.178-.115*climate.ground.x;
    let catchment=alt+.082*(rock-.5)+.082*(up-.65)-.008*light;
    let snow=smoothstep(snow_line-.022,snow_line+.012,catchment)*smoothstep(.38,.78,up);
    let bare=smoothstep(.031,.119,alt+.024*(rock-.5));
    let pine=mix(vec3(.042,.135,.171),vec3(.082,.193,.203),rock);
    let crag=vec3(.162,.195,.266)*(.67+.63*rock);
    let stone=mix(pine,crag,bare);
    let base=mix(stone,vec3(.57,.679,.85),snow);
    let ambient=base*vec3(.69,.78,1.)*(.44+.37*up);
    let beam=mix(vec3(1.,.922,.791),vec3(1.,.481,.242),dusk);
    let colour=ambient+beam*mix(stone,vec3(.83,.78,.73),snow)*light*(1.-clouds*.88)*1.3;
    let alpine=mix(colour,vec3(.011,.028,.052)+base*.22*(moon+.12),night);
    let mist=clamp(.08+.44*r+.46*climate.air.y+.21*clouds+.22*climate.field.z,.0,1.);
    let low=1.-smoothstep(.028,.136+max(.0,r-.4)*.08,slope);
    let haze=climate.haze.rgb;
    let solar=pow(max(0.,dot(ray,sun)),17.)*(1.-night);
    let haze_lit=mix(haze,haze*vec3(1.18,.89,.73),solar);
    let mountain=mix(alpine+climate.optics.x*.36,haze_lit,mix(mist,.99,low*.86));
    return mix(background,mountain,coverage*smoothstep(0.,.042,slope));
}

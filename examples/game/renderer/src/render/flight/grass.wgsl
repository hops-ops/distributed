// Two camera-relative rings of tufts. World cell keys are stable as
// the camera moves. Blade curvature, colour and rotor wash are generated
// by the GPU from the chart and the very same rotor state as the spray.
fn clipped(xy:vec2<f32>)->bool{
    let apron=abs(xy-vec2(-9.,-3.));
    let runway=abs(xy-vec2(216.,0.));
    let remote=abs(xy-vec2(2340.,0.));
    let north=abs(xy-vec2(603.,510.));
    if xy.x< -7000. {
        return all(abs(xy-vec2(-8334.,864.))<vec2(216.15,9.15)) ||
            all(abs(xy-vec2(-16326.,1620.))<vec2(360.15,11.15)) ||
            all(abs(xy-vec2(-16320.,1650.))<vec2(10.15,21.15)) ||
            all(abs(xy-vec2(-16320.,1690.))<vec2(94.15,22.15)) ||
            all(abs(xy-vec2(-16320.,1840.))<vec2(104.15)) ||
            all(abs(xy-vec2(-16320.,1724.))<vec2(94.15,12.15));
    }
    return all(apron<vec2(35.12,19.12)) || all(runway<vec2(216.12,8.14)) ||
        all(remote<vec2(270.11,10.11)) || all(north<vec2(9.1,174.11)) ||
        distance(xy,vec2(-594.,546.))<7.33 || distance(xy,vec2(-2178.,-1278.))<7.33;
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let id=vertex_instance_index;
    let outer=id>=16384u;
    let stride=select(.221,.713,outer);
    let ix=vec2<f32>(f32(id&127u),f32((id>>7u)&127u));
    let index=floor(u.camera.xz/stride)+ix-64.;
    let jitter=vec2(spark(index*.117),spark(index.yx*.113+3.81));
    let root=(index+jitter)*stride;
    let xy=root*vec2(1.,-1.);
    let r=distance(root,u.camera.xz);
    let fade=select(1.-smoothstep(9.,13.38,r),smoothstep(8.,13.,r)*(1.-smoothstep(31.,43.5,r)),outer);
    if fade<.01 || clipped(xy) {return vec3(0.);}
    let elevation=chartHeight(xy);
    let above=abs(u.camera.y-elevation);
    if elevation< -.31 || elevation>192. || above>36. {return vec3(0.);}
    let seed=spark(index*.151+vec2(.418,.774));
    let density=value2(root*.277);
    let dry=value2(root*.059);
    let cut=select(1.,.53,abs(xy.y)<19. && xy.x>0. && elevation<27.);
    let height=fade*cut*(.121+.22*seed+.184*density-.092*dry)*(1.-smoothstep(18.,36.,above));
    let time=clockTime();
    let gust=sin(root.x*.489+root.y*.247-time*1.84+.8*dry)+.412*sin(root.y+time*3.6);
    let tip=p.y;
    let angle=jitter.y*TAU_F;
    let width=select(1.,2.068,outer);
    var offset=turn2(p.xz,angle)*(.594+.736*seed)*width;
    var upright=1.;
    var breeze=vec2(.208,.11)*height*gust;
    for(var i=0u;i<4u;i+=2u){
        let state=flight.craft[i];
        if state.rotor.y>.01 {
            let d=root-state.site.xz;
            let len=length(d);
            let force=state.rotor.y*(1.-smoothstep(4.,12.,len));
            upright*=1.-.72*force;
            breeze+=d/max(.05,len)*force*height*(.978+.24*sin(len*3.-time*12.));
        }
    }
    offset+=breeze*tip*tip;
    return vec3(root.x+offset.x,elevation-.064+height*tip*upright,root.y+offset.y);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let p=s.position;
    let h=clamp(s.uv1.y,0.,1.);
    let close=1.-smoothstep(10.,25.,distance(u.camera.xyz,p));
    let t=clamp(.81*value2(p.xz*.059)+s.color.r*.17+s.color.g*.09,0.,1.);
    let wet=mix(vec3(.055,.173,.088),vec3(.591,.532,.239),t);
    let leaf=wet*(.498+h*.57+close*.095)+vec3(.086,.122,.037)*h;
    let sky=ridgeLight(p);
    let lamps=airfieldLights(p);
    let light=sunlit(p,vec3(0.,1.,0.))*cloudShadow(p)*sky.x*lamps.x;
    let transmission=pow(clamp(dot(normalize(p-u.camera.xyz),SUN),0.,1.),5.);
    let rim=vec3(.416,.313,.071)*h*h*transmission*light;
    return vec4(veil((leaf*(vec3(.41,.483,.626)*sky.y+light*vec3(.667,.552,.327))+rim)*flight.light.yzw
        +(lamps.y+lamps.z*flight.light.x)*GOLD*leaf,p),1.);
}

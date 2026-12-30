fn beacon(phase:f32)->f32{
    return mix(pow(max(0.,cos(phase)),22.),.259,flight.clock.y);
}

fn reflectSky(d:vec3<f32>)->vec3<f32>{
    let sea=mix(vec3(.13,.15,.151),vec3(.261,.329,.346),smoothstep(-1.,0.,d.y));
    let sky=mirroredSky(u.camera.xyz,d);
    return mix(sea*flight.light.yzw,sky,smoothstep(-.13,.068,d.y));
}
// Surface response in display space. The reflected sky already
// includes its twilight exposure. Scale only the scattered light.
fn finishCoat(p:vec3<f32>,n:vec3<f32>,view:vec3<f32>,rgb:vec3<f32>,
    gloss:f32,smoothness:f32,shadow:f32,reflection:vec3<f32>,fresnel:f32,glint:f32)->vec3<f32>{
    let dotSun=clamp(dot(SUN,n),0.,1.);
    let ground=mix(vec3(.425,.408,.391),vec3(.62,.714,.804),n.y*.5+.5);
    let skylight=ground*(.835+.165*shadow);
    let direct=vec3(.763,.628,.436)*dotSun*shadow;
    let spec=gloss*(.76+fresnel*5.191);
    let lobe=gloss*(pow(glint,11.)*.99+pow(glint,smoothness)*5.7+pow(glint,531.)*4.45);
    let specular=lobe*vec3(1.,.921,.759)*shadow;
    let scattered=rgb*(skylight+direct);
    let reflected=mix(scattered*flight.light.yzw,reflection*1.27,clamp(spec,0.,.83));
    var result=reflected+specular*flight.light.yzw;
    if flight.light.x>0. {
        let spill=apronFlood(p,n,view);
        let horizon=max(0.,dot(n,vec3(-.982,.139,-.126)));
        let rim=vec3(.259,.098,.064)*horizon*(rgb+fresnel*.39);
        result+=(spill*(rgb+.023)+rim)*flight.light.x;
    }
    return result;
}

fn compress(rgb:vec3<f32>)->vec3<f32>{
    let bright=max(rgb-.85,vec3(0.));
    return min(rgb,vec3(.85))+bright/(1.+bright*5.);
}

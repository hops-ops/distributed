// Light inside a crystal. The eye's ray bends as it enters, then passes
// through blocks split by old fractures, each turned a little differently, so
// the facets slide past the faces as the camera moves.
fn crystal_block(q:vec3<f32>)->vec2<f32>{
    // Skewed, warped cells: no two fractures run parallel.
    let bent=q+.21*sin(q.yzx*vec3(3.1,2.3,3.7)+1.7*q.zxy);
    let p=vec3(dot(bent,vec3(2.1,.9,-.7)),dot(bent,vec3(-.8,1.5,1.1)),dot(bent,vec3(.6,-1.2,2.3)));
    let cell=floor(p);
    let edge=.5-abs(p-cell-.5);
    let near=min(edge.x,min(edge.y,edge.z));
    return vec2(fract(sin(dot(cell,vec3(127.1,311.7,74.7)))*43758.5453),smoothstep(.035,.0,near));
}
fn crystal_glow(s:VertexOut,view:vec3<f32>,n:vec3<f32>)->vec3<f32>{
    let ray=refract(-view,n,.64);
    let p=s.local_position;
    let grown=magma_noise(p.xz*.33);
    let deep=mix(vec3(.05,.72,.95),vec3(.62,.16,1.),smoothstep(.3,.7,grown+.18*sin(p.y*1.3)));
    var light=vec3(0.);
    var through=1.;
    for(var i=0;i<4;i++){
        let q=p+ray*(.05+.13*f32(i));
        let block=crystal_block(q*(1.+.35*f32(i)));
        // Most blocks are clear; a few catch the light full on.
        let facet=.10+.24*block.x+.95*smoothstep(.86,1.,block.x);
        light+=through*(deep*facet+vec3(.45,.75,.80)*block.y*step(.55,block.x)*.22)*.52;
        through*=.66;
    }
    let pulse=.86+.14*sin(p.y*1.7-climate.field.x*1.1+grown*9.);
    let rim=pow(1.-clamp(dot(view,n),0.,1.),2.5);
    let dark=max(1.-climate.sun.w,underground(s.position));
    return (light+deep*rim*.55)*pulse*mix(.30,1.15,dark);
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    let id=craft(s);
    let moisture=climate.haze.w*(.46+.54*max(0.,s.local_normal.y));
    let paved=pavement(s);
    if use_finish(s,id) && !paved {
        result.metalness=input.metalness*.84;
        result.roughness=max(.16,input.roughness-moisture*.34);
    } else {
        let face=select(-1.,1.,dot(s.normal,input.normal)>=0.);
        result.normal=craft_normal*face;
        result.metalness=select(0.,.66,id==7);
        result.roughness=clamp(craft_detail.b-moisture*.30,.17,.96);
    }
    if paved {
        result.roughness=max(result.roughness,select(.62,.50,id==6)-moisture*.19);
        result.roughness=mix(mix(result.roughness,.36,film.x),.07,film.y);
        result.normal=normalize(mix(result.normal,normalize(s.normal)*select(-1.,1.,dot(s.normal,input.normal)>=0.)+(u.view*vec4(film_tilt.x,0.,film_tilt.y,0.)).xyz,.95*film.y));
    }
    let world_n=(transpose(u.view)*vec4(result.normal,0.)).xyz;
    let view=normalize(u.camera.xyz-s.position);
    if id==10 && s.uv1.x<0. {
        // A smooth glass normal keeps the lamp from shimmering with the
        // neighbouring crystal material's high-frequency mineral relief.
        let axis=normalize((transpose(u.view)*vec4(s.normal,0.)).xyz);
        let facing=select(-1.,1.,dot(axis,view)>=0.);
        result.normal=normalize(s.normal)*facing;
        result.metalness=0.;
        let wet=deposition(s.position).y;
        result.roughness=.20-.08*wet;
        result.emissive=window_light(s,view,axis*facing,wet);
        return result;
    }
    let R=reflect(-view,world_n);
    let sky=mix(vec3(.037,.048,.033),climate.haze.rgb,smoothstep(-.46,.63,R.y));
    let fresnel=pow(1.-clamp(dot(view,world_n),.0,1.),4.);
    let gloss=.012+(.14+.17*fresnel)*(1.-result.roughness);
    result.emissive=sky*gloss*(.38+result.metalness+moisture*.55)*(.18+.82*climate.sun.w)*(1.-.92*underground(s.position));
    if film.x>0. {
        let much=.02+.98*pow(1.-clamp(dot(view,world_n),0.,1.),5.);
        result.emissive=mix(result.emissive,much*overhead(R),mix(.35*film.x,1.,film.y));
        result.emissive+=much*mix(film.x,1.,film.y)*gleam(s.position,R,mix(.24,.05,film.y));
    }
    if id==10 || id==7 {
        let sun=pow(max(0.,dot(R,climate.sun.xyz)),24.);
        let sheen=select(.13,.24,id==10);
        result.emissive+=s.color.rgb*(sheen*(.58+.72*fresnel)+.48*sun*climate.sun.w);
    }
    if id==10 && s.color.b>max(.5,s.color.r) {
        result.emissive+=crystal_glow(s,view,normalize((transpose(u.view)*vec4(normalize(s.normal),0.)).xyz));
        result.roughness=min(result.roughness,.24);
    }
    // Warm lanterns and stained glass also glow after sunset.
    if id==10 && s.color.r>s.color.b*1.85 && s.color.r>s.color.g*1.24 {
        let dusk=1.-smoothstep(.09,.64,climate.sun.w);
        let pane=.8+.2*smoothstep(-.9,.8,sin(dot(s.local_position.xz,vec2(5.1,-3.2))));
        result.emissive+=vec3(1.31,.404,.092)*pane*(.18+1.16*dusk);
    }
    if id==12 {
        let h=max(.0,s.local_position.y-LAVA_LEVEL);
        let p=s.local_position;
        let undulation=sin(dot(p.xz,vec2(2.7,1.85))-lava_flow()*3.2);
        let source=.52+.4*magma_noise(p.xz*vec2(1.8,.89)+vec2(lava_flow()*.12));
        let spill=exp(-2.10*h)*(.70+.23*undulation)*(.42+.80*molten.state.y)*source;
        result.emissive+=vec3(1.36,.202,.017)*spill*(.56+.64*craft_detail.w);
    }
    if paved && (finish_code(s)&CITY)!=0 {
        result.emissive=(result.emissive+road_light.rgb)*(1.-road_light.w);
    }
    result.emissive+=growth_light;
    if s.uv1.x>.001 {
        for(var i=0u;i<light_count();i++){
            if light_type(i)==1. {
                let delta=s.position-u.light_position[i].xyz;
                result.emissive+=u.light_color[i].rgb*max(0.,1.-dot(delta,delta)*.45)*.026*s.uv1.x;
            }
        }
    }
    return without_sky(s,result,.24);
}

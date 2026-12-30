// Thin pigment admits angled sunlight. Coral, pods and the stone substrate
// keep a denser response. Surface rain briefly sharpens the reflected sky.
// A cut leaf: the sun and the sky shine through it, and it has a little wax.
fn leaf_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    result.shadow_position=vec3(1.e6);
    let side=select(-1.,1.,dot(s.normal,input.normal)>=0.);
    result.normal=leaf_normal*side;
    result.metalness=0.;
    result.roughness=leaf_rough*(1.-.48*max(climate.haze.w,select(0.,.8,s.uv.y<0.)));
    // A thin leaf that is seen from its edge is no mirror.
    result.roughness=mix(1.,result.roughness,smoothstep(0.,.45,dot(result.normal,normalize(-s.view_position))));
    let n=(transpose(u.view)*vec4(result.normal,0.)).xyz;
    result.emissive=leaf_pigment*vec3(1.22,1.02,.90)*leaf_thin*through_leaf(s.position,n);
    return locally_lit(s,result,leaf_pigment,n,1.-indoors(s.position),.4*leaf_thin,1.);
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    result.shadow_position=vec3(1.e6);
    let id=organ_id(s);
    if carved {return leaf_surface(s,input);}
    let leaf=id==0 || id==7;
    let petal=id==1;
    let pad=id==2;
    let pod=id==6;
    let wax=select(.0,1.,pod||pad);
    let wet=max(climate.haze.w,select(0.,.86,s.uv.y<0.));
    let eye=normalize(-s.view_position);
    let world_n=normalize((transpose(u.view)*vec4(input.normal,0.)).xyz);
    let facing=clamp(dot(eye,input.normal),0.,1.);
    let edge=pow(1.-facing,3.);
    let translucence=select(select(.025,.16,leaf||pad),.24,petal);
    let transmission=clamp(.33-dot(world_n,climate.sun.xyz),0.,1.);
    let lit=climate.solar.rgb*climate.solar.w*below_clouds(s.position)*transmission;
    let thin=translucence*(1.-.31*tissue.r)*(.44+.56*facing);
    let fresnel=climate.haze.rgb*(.11+.89*climate.sun.w)*edge;
    result.roughness=clamp(.77-.25*wet-.18*wax+vein_relief*.23,.24,.91);
    result.metalness=0.;
    result.emissive=s.color.rgb*(lit*thin+.033*climate.sun.w+lamplight(s.position))
        +fresnel*(.022+.08*wet+.072*wax);
    return locally_lit(s,result,s.color.rgb,world_n,1.-indoors(s.position),thin,1.-.2*tissue.r);
}

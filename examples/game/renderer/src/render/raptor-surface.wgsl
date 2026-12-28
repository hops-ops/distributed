fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    m.shadow_position=vec3(1.e6);
    let part=i32(round(s.uv.x));
    let sheen=u.custom[2];
    let color=s.color.rgb;
    let v=normalize(-s.view_position);
    // The surface normal follows the bending primary, including its twist.
    let g=cross(dpdy(s.view_position),dpdx(s.view_position));
    if (part==1 || part==2) && dot(g,g)>1.e-19 {
        m.normal=normalize(select(-g,g,dot(v,g)>0.));
    }
    let edge=pow(1.-clamp(dot(m.normal,v),0.,1.),3.);
    m.roughness=select(.76,.17,part==4);
    m.metalness=0.;
    m.emissive=color*select(.044,.26,part==4)+edge*color*.13;
    // The same charge travels along the vanes during the stoop and mend.
    if part==1 || part==2 {
        // A narrow gold or silver band grows in with the level-two trait.
        let rank=u.custom[3].w;
        if rank>=2. {
            let band=1.-smoothstep(.014,.039,abs(s.uv.y-.86));
            let trim=mix(vec3(.66,.31,.053),vec3(.21,.69,.74),u.custom[3].y);
            m.emissive+=trim*band*(.17+min(rank,13.)*.013);
            m.roughness-=.35*band;
        }
        let line=1.-smoothstep(.02,.19,abs(s.uv.y-sheen.w));
        m.emissive+=sheen.rgb*(line*.92+edge*.42+.08);
    }
    return without_sky(s,m,.48);
}

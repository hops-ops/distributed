fn transform_light_color(s:VertexOut,i:u32,color:vec3<f32>)->vec3<f32>{
    return select(screened(i,indoors(s.position))*color,dazzle*color,light_type(i)==0.);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if u.custom[3].w < -0.5 {
        // Dither only between the orbit camera and its subject. Keep
        // shadows, attack signals and the actors in front of the player.
        let height=u.custom[0].w;
        let radius=-.5*u.custom[3].w*length(u.model[0].xyz);
        let low=(u.view*u.model*vec4(0.,height*.21,0.,1.)).xyz;
        let high=(u.view*u.model*vec4(0.,height*.92,0.,1.)).xyz;
        let axis=high-low;
        let along=clamp(-dot(low,axis)/max(dot(axis,axis),.0001),0.,1.);
        let clearance=length(low+axis*along);
        let eye=smoothstep(radius*.88,radius+.62,clearance);
        let close=smoothstep(.19,.68,length(s.view_position));
        let between=smoothstep(1.15,2.9,climate.edge.z+s.view_position.z);
        let central=1.-smoothstep(.46,1.14,length(s.view_position.xy));
        let coverage=min(min(eye,close),1.-.77*between*central);
        let pattern=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
        if coverage<=pattern {discard;}
    }
    let water=u.custom[3].z;
    // The local pose may raise the weapon into the eye view, so classify
    // immersion from the actual transformed world height.
    let depth=water-s.position.y;
    let immersion=smoothstep(-.05,.05,depth)*step(.002,u.custom[2].w);
    let finish=i32(round(s.uv.y));
    let signal=finish==7;
    let wet=clamp(climate.haze.w+immersion*.91,.0,1.);
    let warmth=u.custom[1].w;
    let flash=u.custom[3].x;
    let tint=base.rgb*(1.-wet*.12);
    let armor=mix(tint,vec3(.11,.45,.45),immersion*select(.23,.07,signal));
    let warn=vec3(.85,.09,.014)*warmth*warmth;
    return vec4(mix(armor+warn,vec3(.99,.82,.57),flash*.75),1.);
}

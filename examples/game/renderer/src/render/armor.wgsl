fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if in_the_way(s) {discard;}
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

// Share the leaf silhouette with the shadow pass. Small-scale bark
// features use the tree's local coordinates, so rebasing cannot slide them.
fn shade(s:VertexOut,base:vec4f)->vec4f {
    let pigment=shadow_payload(s).xyz;
    let wood=s.uv.y<0.;
    let chart=vec2f(select(1.,FROND,plant_kind(s.uv)==FERN),1.);
    let fine=max(max(length(dpdx(s.uv)*chart),length(dpdy(s.uv)*chart)),.0001);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2f(.06711,.005838))));
    if indoors(s.position)>.5 || dither<sight_mask(vec2f(0.),0.,s) {discard;}
    var color=pigment;
    var coverage=1.;
    if wood {
        let p=s.local_position;
        let grain=leaf_noise((p.xz+vec2f(.12,.035)*p.y)*36.);
        let moss=(1.-smoothstep(.07,.92,-1.-s.uv.y))*smoothstep(.21,.81,grain);
        color=mix(pigment*(.76+.49*grain),vec3f(.087,.106,.029),moss*.54);
    } else {
        let leaf=spray(s.uv,fine);
        let facing=abs(dot(normalize(s.normal),normalize(s.view_position)));
        coverage=clamp(leaf.inside/fine+.5,0.,1.)*step(fract(leaf.key*7.7)*.35,facing);
        if coverage<=0. {discard;}
        color=mix(pigment*(.51+1.25*leaf.tone),vec3f(.128,.121,.112),leaf.wood);
    }
    let snow=climate.ground.x*smoothstep(.18,.65,s.local_normal.y);
    return vec4f(mix(color*(1.-.24*climate.haze.w),vec3f(.83,.88,.93),snow),coverage);
}

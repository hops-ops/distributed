// Vesper on the software practice field. Skinning and the animated
// silhouette are shared with the full material. Shade only the albedo.
fn shade(s:VertexOut,base:vec4f)->vec4f {
    let dist=length(s.view_position);
    let cut=u.custom[3].w;
    let kind=u.custom[7].x;
    if cut>0. && (kind<3. || kind==10. || kind==14. || (kind>=4. && kind<=7.) || dist<cut) {discard;}
    if cut<0. && dist<.68 {
        let mask=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2f(.06711056,.00583715))));
        if smoothstep(.19,.68,dist)<=mask {discard;}
    }
    let dye=u.custom[6];
    var c=base.rgb;
    if kind==1. {
        c=mix(c,dye.rgb*dye.rgb*.5,smoothstep(-3.,5.,s.uv2.x));
    } else if kind==2. {
        let r=length(s.uv-.5);
        c*=mix(dye.rgb*dye.rgb,vec3f(.83),smoothstep(.155,.20,r))*mix(.05,1.,smoothstep(.077,.097,r));
    } else if dye.w==2. || dye.w==5. {
        c=dye.rgb*dye.rgb*clamp(dot(c,vec3f(8.,30.,4.)),.19,1.8);
    } else if dye.w!=4. {
        let tint=select(dye.rgb,mix(vec3f(1.),dye.rgb,.74),dye.w==3.);
        c*=tint*tint;
    }
    let n=normalize(s.normal);
    let sun=(u.view*vec4f(normalize(vec3f(-.82,1.,.55)),0.)).xyz;
    let sky=dot(n,u.view[1].xyz);
    let light=vec3f(.47,.56,.66)*(.81+.19*sky)+vec3f(1.24,.98,.75)*max(0.,dot(n,sun));
    let edge=1.-abs(dot(n,normalize(s.view_position)));
    let linear=c*light+.028*edge*edge;
    let color=sqrt(linear/(linear+.74));
    let hit=mix(color,vec3f(.99,.82,.57),.75*u.custom[3].x);
    return vec4f(hit,base.a);
}

// The practice sites have fixed afternoon light. In the world sample the
// same sun, hemisphere and nearby point lights as the rest of the room.
fn diffuse_light(s:VertexOut,n:vec3f)->vec3f {
    if FATHOM {
        let sun=(u.view*vec4f(normalize(vec3f(-.82,1.,.55)),0.)).xyz;
        let sky=dot(n,u.view[1].xyz);
        return vec3f(.47,.56,.66)*(.81+.19*sky)+vec3f(1.24,.98,.75)*max(0.,dot(n,sun));
    }
    var light=u.ambient.rgb;
    for(var i=0u;i<u32(u.material.w);i++){
        let pos=u.light_position[i];
        let source=u.light_color[i].rgb;
        let params=u.light_params[i];
        let direction=(u.view*vec4f(pos.xyz,0.)).xyz;
        if pos.w==3. {
            light+=mix(params.rgb,source,.5+.5*dot(n,direction));
        } else if pos.w==0. {
            light+=source*max(0.,dot(n,direction));
        } else if pos.w==1. {
            let delta=(u.view*vec4f(pos.xyz-s.position,0.)).xyz;
            let d2=max(.04,dot(delta,delta));
            let fade=select(1.,max(0.,1.-d2/max(.01,params.x*params.x)),params.x>0.);
            light+=source*(max(0.,dot(n,delta)*inverseSqrt(d2))*fade*fade/d2);
        }
    }
    return light*.31831;
}

// The full material and this albedo pass use the same animated silhouette.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return vesper_deform(p,n,uv);}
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
        c=mix(c,dye.rgb*dye.rgb*.5,smoothstep(-3.,5.,s.uv2.x)*f32(dye.w==6.));
    } else if kind==2. {
        let r=length(s.uv-.5);
        c*=mix(dye.rgb*dye.rgb,vec3f(.83),smoothstep(.155,.20,r))*mix(.05,1.,smoothstep(.077,.097,r));
        // TEXCOORD_1 is the distance to the upper lid in millimetres.
        c*=1.-.6*exp(-.4*max(s.uv1.x,0.));
    } else if dye.w==2. || dye.w==5. {
        c=dye.rgb*dye.rgb*clamp(dot(c,vec3f(8.,30.,4.)),.19,1.8);
    } else if dye.w!=4. {
        let tint=select(dye.rgb,mix(vec3f(1.),dye.rgb,.74),dye.w==3.);
        c*=tint*tint;
    }
    let n=normalize(s.normal);
    let light=diffuse_light(s,n);
    let edge=1.-abs(dot(n,normalize(s.view_position)));
    let linear=c*light+.028*edge*edge;
    var color=sqrt(linear/(linear+.74));
    if dye.w==4. {color+=vec3f(.05,.62,.77)*smoothstep(.29,.53,color.b);}
    let depth=u.custom[3].z-s.position.y;
    let wet=smoothstep(-.05,.05,depth)*step(.002,u.custom[2].w);
    color=mix(color,vec3f(.11,.45,.45),.21*wet);
    let hit=mix(color,vec3f(.99,.82,.57),.75*u.custom[3].x);
    return vec4f(hit,base.a);
}

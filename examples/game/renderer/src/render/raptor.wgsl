// Stop the wrist on the upstroke, then let it sweep past the elbow.
// Model-space pivots keep the vanes joined at every angle.
fn turn_feather(p:vec2<f32>, a:f32)->vec2<f32> {
    let c=cos(a);
    let s=sin(a);
    return vec2(c*p.x-s*p.y,s*p.x+c*p.y);
}
var<private> feather_normal:vec3<f32>;
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32> {
    let joint=i32(round(uv.x));
    let wing=u.custom[0];
    let body=u.custom[1];
    var q=p;
    feather_normal=n;
    if joint>=26 {
        return select(vec3(0.),p,charm_shown(joint,u.custom[3].w));
    }
    if joint==1 || joint>=14 {
        let side=sign(p.z);
        let span=abs(p.z);
        let wrist=vec2(.404,.083);
        let elbow=vec2(.06,.072);
        let bend=smoothstep(.285,.525,span);
        var tip=vec2(span,p.y);
        tip=turn_feather(tip-wrist,wing.y*bend)+wrist;
        tip=turn_feather(tip-elbow,wing.x)+elbow;
        let spread=turn_feather(vec2(tip.x-.28,p.x),-wing.z*bend);
        q=vec3(spread.y,tip.y+(p.x-.03)*wing.w*bend,(spread.x+.28)*side);
        // Elbow back, wrist forward. The forearm coverts line up
        // over the secondaries, then the primaries sweep back to
        // overlap beside the tail. Keep the upper surface outwards.
        let sweep=max(u.custom[4].w,smoothstep(.18,.974,u.custom[3].z));
        let behind=.146-p.x;
        let cover=span+.46*behind;
        let slope=.077+.079*smoothstep(.058,.35,span);
        let shell=.017+.092*smoothstep(.061,.24,cover)+.49*(p.y-.044);
        var tuck=vec3(-.074+.479*span-.854*behind,
                      slope-.278*span-.178*behind,
                      side*(shell-.039*smoothstep(.27,.46,behind)));
        if joint>=16 {
            let finger=f32(joint-16)/9.;
            let t=uv.y;
            let across=side*(uv.x-f32(joint))*2.5;
            let reach=select(.455,.385,u.custom[3].y>.5)-
                .175*abs(finger-.29)-.071*(1.-smoothstep(.0,.22,finger));
            let end=vec3(-reach,-.049+.092*finger,.037+.034*finger);
            let start=vec3(.084-.147*finger,.035-.104*finger,.107);
            let width=.026*(.31+.69*smoothstep(0.,.46,t))*(1.-.56*smoothstep(.9,1.,t));
            let root=mix(start,end,t-.031*across*across*smoothstep(.883,1.,t));
            let roof=.018*sin(3.142*t)-.004*across*across;
            tuck=vec3(root.x,root.y+width*across,(root.z+roof)*side);
        }
        q=mix(q,tuck,sweep);
    } else if joint==2 {
        feather_normal=vec3(turn_feather(n.xy,body.x),n.z);
        q=vec3(turn_feather(p.xy+vec2(.17,0.),body.x)-vec2(.17,0.),p.z*body.y);
    } else if joint==5 || joint==10 || joint==11 {
        // The leg was built in the standing frame. Close the toes
        // first, then release the lower leg as the wings open.
        let grip=u.custom[5];
        let flex=u.custom[4].z;
        let toe=grip.xy+vec2(-.012,.011);
        let curl=select(0.,-clamp((p.x-toe.x)*67.,-1.,1.)*flex*.81,joint>=10);
        let digits=toe+turn_feather(p.xy-toe,curl);
        let hinge=vec2(.008,-.073);
        let angle=body.z-grip.w;
        let lift=turn_feather(hinge,-grip.w)+turn_feather(digits-hinge,angle);
        let centre=grip.z*(1.-u.custom[3].z)*smoothstep(.077,.185,-p.y);
        q=vec3(lift,p.z-centre);
        feather_normal=vec3(turn_feather(n.xy,angle+curl),n.z);
    } else if joint==8 || joint==9 {
        let keel=vec3(.014,.014,0.);
        let root=normalize((p-keel)*vec3(.27,1.,1.));
        feather_normal=mix(select(-n,n,dot(n,root)>0.),root,.61);
    } else if joint>=3 && joint<=7 {
        let neck=vec2(.214,0.);
        let face=turn_feather(p.xz-neck,body.w)+neck;
        let centre=vec2(.214,.114);
        let level=turn_feather(vec2(face.x,p.y)-centre,-u.custom[3].x*.78-.09);
        q=vec3(centre+level,face.y);
        var normal=n;
        if joint==7 {
            // Blend each tuft into the curvature of the skull. Preserve
            // the tilt toward its tip without faceting the facial disc.
            let root=normalize((p-vec3(centre,0.))*vec3(.76,1.,.89));
            normal=mix(select(-n,n,dot(n,root)>0.),root,.72);
        }
        let azimuth=turn_feather(normal.xz,body.w);
        feather_normal=vec3(turn_feather(vec2(azimuth.x,normal.y),-u.custom[3].x*.78-.09),azimuth.y);
    }
    return q;
}

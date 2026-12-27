// Stop the wrist on the upstroke, then let it sweep past the elbow.
// Model-space pivots keep the vanes joined at every angle.
fn turn_feather(p:vec2<f32>, a:f32)->vec2<f32> {
    let c=cos(a);
    let s=sin(a);
    return vec2(c*p.x-s*p.y,s*p.x+c*p.y);
}
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32> {
    let joint=i32(round(uv.x));
    let wing=u.custom[0];
    let body=u.custom[1];
    var q=p;
    if joint==1 {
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
        // Fold the wrist back along the flanks. Long primaries overlap
        // behind the rump, and the upper arm covers their roots.
        let sweep=smoothstep(.04,.98,u.custom[3].z);
        let along=p.x-.1;
        let roof=clamp(1.-abs(span-.31)*1.35,.28,1.);
        let tuck=vec3(.195-.62*span+along*.27,
                      .076+along*.33+(p.y-.08)*.68,
                      side*(.035+.101*roof+(p.y-.07)*.29));
        q=mix(q,tuck,sweep);
    } else if joint==2 {
        q=vec3(turn_feather(p.xy+vec2(.17,0.),body.x)-vec2(.17,0.),p.z*body.y);
    } else if joint==5 {
        let ankle=vec2(-.03,-.096);
        q=vec3(ankle+turn_feather(p.xy-ankle,body.z),p.z);
    } else if joint>=3 {
        let neck=vec2(.214,0.);
        let face=turn_feather(p.xz-neck,body.w)+neck;
        let centre=vec2(.214,.114);
        var height=p.y;
        if joint==4 {
            height=mix(p.y,.13,u.custom[4].x*.98);
        }
        let level=turn_feather(vec2(face.x,height)-centre,-u.custom[3].x*.78-.09);
        q=vec3(centre+level,face.y);
    }
    return q;
}

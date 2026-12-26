// +X forward, +Z right. One mesh for each ride, one set of constants
// for both the depth and colour passes. Tag 0 is the sprung body.
fn wheel_rotate(p:vec2<f32>,a:f32)->vec2<f32> {
    let s=sin(a);
    let c=cos(a);
    return vec2(c*p.x-s*p.y,s*p.x+c*p.y);
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    let code=i32(round(uv.x));
    let car=u.custom[0];
    let action=u.custom[1];
    var q=p;
    if code==1 || code==2 {
        let centre=vec2(select(-car.x,car.x,code==1),car.y);
        if u.custom[2].x>.1 {
            // A car or truck has four independent contact patches. Only the
            // sprung body follows weight transfer under braking and cornering.
            let right=p.z>0.;
            let spin=select(u.custom[5].zw,u.custom[5].xy,code==1);
            let wheel=wheel_rotate(p.xy-centre,-select(spin.x,spin.y,right))+centre;
            if code==2 { return vec3(wheel,p.z); }
            let pivot=vec2(car.x,sign(p.z)*u.custom[2].x);
            let dir=wheel_rotate(vec2(wheel.x,p.z)-pivot,-select(car.z,action.x,right))+pivot;
            return vec3(dir.x,wheel.y,dir.y);
        }
        let wheel=wheel_rotate(p.xy-centre,-car.z)+centre;
        q=vec3(wheel,p.z);
    }
    if code==11 || code==12 {
        let axle=select(-car.x,car.x,code==11);
        let centre=vec2(axle,car.y);
        let wheel=wheel_rotate(p.xy-centre,-car.z)+centre;
        let pivot=vec2(axle,0.);
        let dir=wheel_rotate(vec2(wheel.x,p.z)-pivot,-sign(axle)*.5*car.w)+pivot;
        q=vec3(dir.x,wheel.y,dir.y);
    }
    if code==13 {
        let pivot=vec2(.066,0.);
        return vec3(q.x,wheel_rotate(q.yz-pivot,-action.z)+pivot);
    }
    if code==14 || code==15 {
        let centre=vec2((floor(p.x/.085)+.5)*.085,car.y);
        q=vec3(wheel_rotate(q.xy-centre,-car.z)+centre,p.z);
    }
    if code==6 || code==7 {
        let bb=vec2(-.014,.296);
        let pedal=wheel_rotate(p.xy-bb,-action.x)+bb;
        q=vec3(pedal,p.z);
    }
    if code==1 || code==3 {
        let pivot=vec2(car.x,0.);
        let dir=wheel_rotate(q.xz-pivot,-car.w)+pivot;
        q=vec3(dir.x,q.y,dir.y);
    }
    if code==8 && u.custom[2].y>.5 {
        let hinge=vec2(-.208,.316);
        q=vec3(wheel_rotate(q.xy-hinge,-1.085)+hinge,q.z*.627);
    }
    if code==9 || code==10 {
        let centre=select(u.custom[3],u.custom[4],code==10);
        let shifted=wheel_rotate(q.yz-centre.yz,centre.w)+centre.yz;
        q=vec3(q.x+select(0.,.17*(shifted.x-q.y),code==9),shifted);
    }
    if code==0 || code==3 || (code>=8 && code<=10) {
        let suspension=wheel_rotate(q.xy-vec2(0.,.42),action.y);
        q=vec3(suspension.x,suspension.y+.42, q.z);
    }
    if code==4 || code==5 || code==14 || code==15 {
        let stride=select(u.custom[5],u.custom[4],code==4 || code==14);
        q+=stride.xyz;
    }
    if code>=11 { return q; }
    let lean=wheel_rotate(q.yz,-action.z);
    return vec3(q.x,lean);
}

// +X forward, +Z right. One mesh for each ride, one set of constants
// for both the depth and colour passes. Tag 0 is the sprung body.
fn wheel_rotate(p:vec2<f32>,a:f32)->vec2<f32> {
    let s=sin(a);
    let c=cos(a);
    return vec2(c*p.x-s*p.y,s*p.x+c*p.y);
}

// Room-local pivot encoded in two 64 m cells, with the hinge slot
// and path of swing outside the fractional cell. One row per block.
fn fixture_slot(uv:vec2<f32>)->u32 {
    return (u32(uv.x/64.)-2u)%24u;
}
fn fixture_angle(uv:vec2<f32>)->f32 {
    let i=fixture_slot(uv);
    return u.custom[i/4u][i%4u];
}
fn fixture(p:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    let i=fixture_slot(uv);
    let pivot=fract(uv/64.)*64.-32.;
    let param=fixture_angle(uv);
    if i>=8u {
        // A collapsed lintel or splintered entry leaves the passage clear.
        if param>5. {return vec3(pivot.x,-1.,pivot.y);}
        let angle=select(param,-param,uv.x>=1664.);
        let point=wheel_rotate(p.xz-pivot,angle)+pivot;
        return vec3(point.x,p.y,point.y);
    }
    if param==0. {return p;}
    let yaw=floor(param*.25)*.41887902;
    let lean=fract(param*.25)*4.;
    let axis=vec2(cos(yaw),sin(yaw));
    let radius=select(.142,.23,i==5u);
    let arm=dot(p.xz-pivot,axis);
    let q=wheel_rotate(vec2(arm,p.y-radius),-lean);
    let slide=select(.0,.72,i==5u || i==4u)*sin(lean);
    let toe=p.xz+axis*(q.x-arm+slide);
    return vec3(toe.x,max(.027,q.y+radius),toe.y);
}

// Each body gets eight normalized damage grades. Interpolate across
// adjoining sectors to keep the bonnet, glazing, trim and badges together.
fn panel_grade(i:u32)->f32 {
    return u.custom[6u+(i%8u)/4u][i%4u];
}
fn panel_wear(p:vec3<f32>)->f32 {
    let size=u.custom[8];
    if size.w<.5 || dot(p.xz,p.xz)<.001 {return 0.;}
    let q=vec2(p.x,-p.z)/max(size.xy,vec2(.05));
    let sector=atan2(q.y,q.x)*1.273239545+8.;
    let i=u32(floor(sector));
    let weight=smoothstep(.18,.82,fract(sector));
    return mix(panel_grade(i),panel_grade(i+1u),weight);
}
fn crumple(p:vec3<f32>)->vec3<f32> {
    let shape=u.custom[8];
    let wear=panel_wear(p);
    let grade=smoothstep(.148,1.,wear);
    let q=p.xz/max(shape.xy,vec2(.05));
    let edge=smoothstep(.48,.96,max(abs(q.x),abs(q.y)));
    let crush=grade*edge*(1.-.8*smoothstep(.84,1.52,p.y));
    let wave=sin(p.x*14.1+p.z*9.8-p.y*2.1);
    let end=smoothstep(.55,.93,abs(q.x));
    let roof=smoothstep(.61,.79,p.y)*(1.-smoothstep(.81,1.2,p.y));
    let shift=vec3(-.146*shape.x*q.x*end*(.89+.11*wave),
        min(.21,shape.z*.13)*(.16*wave+roof*(.73+.25*wave)-.29),
        -.109*shape.y*q.y*(1.-.38*end));
    return p+crush*shift;
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    if uv.x>=128. {return fixture(p,uv);}
    let code=i32(round(uv.x));
    let car=u.custom[0];
    let action=u.custom[1];
    var q=p;
    let leaf=code>=16 && code<=19;
    if (code==0 || leaf) && u.custom[8].w>.5 {q=crumple(p);}
    // Front and rear doors rotate around the same hinge in shadow,
    // colour and the Vesper hand target. A swung door keeps its dents.
    if leaf {
        let slot=code-16;
        let side=select(-1.,1.,slot%2==1);
        let truck=car.x>1.5;
        let pivot=vec2(select(select(.853,-.23,slot>=2),2.57,truck),
            side*select(.875,.933,truck));
        let dir=wheel_rotate(q.xz-pivot,-side*u.custom[10][u32(slot)])+pivot;
        q=vec3(dir.x,q.y,dir.y);
    }
    if code==1 || code==2 {
        let centre=vec2(select(-car.x,car.x,code==1),car.y);
        if u.custom[2].x>.1 {
            // A car or truck has four independent contact patches. Only the
            // sprung body follows weight transfer under braking and cornering.
            let right=p.z>0.;
            let spin=select(u.custom[5].zw,u.custom[5].xy,code==1);
            let lift=select(u.custom[12].zw,u.custom[12].xy,code==1);
            let flat=select(u.custom[13].zw,u.custom[13].xy,code==1);
            // The tread turns through a fixed contact patch as the rim
            // sinks. Flatten the rubber only below the wheel centre.
            let tyre=wheel_rotate(p.xy-centre,-select(spin.x,spin.y,right))+centre;
            let wheel=vec2(tyre.x,max(tyre.y,select(flat.x,flat.y,right))+select(lift.x,lift.y,right));
            if code==2 { return vec3(wheel,p.z); }
            let pivot=vec2(car.x,sign(p.z)*u.custom[2].x);
            let dir=wheel_rotate(vec2(wheel.x,p.z)-pivot,-select(car.z,action.x,right))+pivot;
            return vec3(dir.x,wheel.y,dir.y);
        }
        let wheel=wheel_rotate(p.xy-centre,-select(u.custom[3].w,car.z,code==1))+centre;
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
    if leaf || code==0 || code==3 || (code>=8 && code<=10) {
        let suspension=wheel_rotate(q.xy-vec2(0.,.42),action.y);
        q=vec3(suspension.x,suspension.y+.42, q.z);
    }
    if code==4 || code==5 || code==14 || code==15 {
        let stride=select(u.custom[5],u.custom[4],code==4 || code==14);
        q+=stride.xyz;
    }
    if code>=11 && !leaf { return q; }
    let lean=wheel_rotate(q.yz,-action.z);
    return vec3(q.x,lean);
}

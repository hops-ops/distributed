// What the walls of a house and the glass in them have to know alike.

// Which way a face goes up, along its two sides: `h` is the height of a place
// `on` it. Shorter than 1 the more level the face is.
fn uphill(on:vec2<f32>,h:f32)->vec2<f32>{
    let x=dpdx(on); let y=dpdy(on);
    let d=x.x*y.y-x.y*y.x;
    let g=vec2(dpdx(h)*y.y-dpdy(h)*x.y,dpdy(h)*x.x-dpdx(h)*y.x)/select(d,1.e-12,abs(d)<1.e-12);
    return g/max(length(g),1.);
}
// Where a house opens so that one sees who is in it: its near walls and its
// roof, but not the floor.
fn opened(s:VertexOut)->f32{
    let v=s.view_position;
    let hero=indoors(vec3(climate.wonder.z,climate.house[1].x-1.,climate.wonder.w));
    let room=hero*(1.-smoothstep(2.7,3.4,length(v.xy)))*smoothstep(.2,1.1,climate.edge.z+v.z)*step(.25,climate.edge.z);
    // What one stands on stays, and all below that.
    let floor=indoors(s.position)*(1.-smoothstep(.02,.10,s.position.y-storey(climate.woods.z+.5).x));
    return max(room,sight_mask(vec2(0.),0.,s))*(1.-step(.01,floor));
}
// How open a wall is there: 0 west, 1 east, 2 south, 3 north. `on` goes from its
// west or south end to the other, and from the floor to the eaves.
fn wall_open(side:i32,on:vec2<f32>)->f32{
    let q=clamp(on*vec2(48.,12.)-.5,vec2(0.),vec2(46.999,10.999));
    let i=vec2<i32>(q); let f=q-floor(q);
    var open=0.;
    for(var k=0;k<4;k++){
        let c=vec2(k&1,k>>1u);
        let at=i.x+c.x+48*(i.y+c.y+12*side);
        let w=select(1.-f,f,c==vec2(1));
        let packed=u32(climate.light[1144+at/4][at%4]);
        open+=w.x*w.y*f32(packed&255u)/255.;
    }
    return open;
}
// How far a ray goes along x (0) or back (1) before an inner wall stands in its way. It
// begins among the places where the light is known, and goes on so many of them.
fn walled(from_:vec2<f32>,way:vec2<f32>,level:i32,k:i32)->f32{
    let on=select(-1,1,way[k]>0.);
    // At an outer wall it is half a place outside of them.
    for(var i=clamp(i32(floor(from_[k])),0,8);i>=0&&i<9;i+=on){
        let side=from_[1-k]+way[1-k]*max((f32(i)+.5-from_[k])/way[k],0.);
        if side<-.5 || side>9.5 {break;}
        let j=clamp(i32(side+.5),0,9);
        let wall=500*k+select(i+10*j,j+10*i,k==1)+100*level;
        let stands=climate.light[1720+wall/4][wall%4];
        let far=(f32(i)+stands-from_[k])/way[k];
        if stands<=1. && far>0. {return far;}
    }
    return 1.e6;
}
// The one of both halls where a place is.
fn room_around(at:vec3<f32>)->vec4<f32>{
    let ahead=climate.house[3]; let wall=min(at.xz-ahead.xy,ahead.zw-at.xz);
    return select(climate.house[0],ahead,min(wall.x,wall.y)>0.);
}
// How far a ray goes in a hall before it is at a wall in x, at the ceiling or the
// floor in y, and at a wall in z.
fn ends(at:vec3<f32>,ray:vec3<f32>)->vec3<f32>{
    let up=storey(at.y); let own=room_around(at); let all=grounds();
    let lo=vec3(own.x,up.x,own.y);
    let hi=vec3(own.z,up.y,own.w);
    let way=select(ray,vec3(1.e-4),abs(ray)<vec3(1.e-4));
    let far=(mix(lo,hi,step(vec3(0.),way))-at)/way;
    let places=10./(all.zy-all.xw);
    let from_=(at.xz-all.xw)*places-.5;
    let level=i32(height(at.y)+.5);
    return min(far,vec3(walled(from_,way.xz*places,level,0),far.y,walled(from_,way.xz*places,level,1)));
}
// What a ray meets in a hall: its walls, its ceiling or its floor, which are this
// bright, or what is outside of a window, a door or a hole. What is not polished
// draws those out, the more the further away they are.
fn hall(at:vec3<f32>,ray:vec3<f32>,walls:vec3<f32>,dull:f32)->vec3<f32>{
    let own=room_around(at);
    let lo=vec3(own.x,climate.house[1].z,own.y);
    let hi=vec3(own.z,ceiling(),own.w);
    let way=select(ray,vec3(1.e-4),abs(ray)<vec3(1.e-4));
    let far=ends(at,ray);
    if far.y<min(far.x,far.z) {return walls*select(vec3(.45,.30,.18),vec3(1.),way.y>0.);}
    let there=(at+way*min(far.x,far.z)-lo)/(hi-lo);
    let west=far.x<far.z;
    // An inner wall has no windows, and of those of a room in front nothing is known.
    let edge=select(there.z,there.x,west);
    if min(edge,1.-edge)>.01 || any(own!=climate.house[0]) {return walls;}
    let side=select(select(3,2,way.z>0.),select(0,1,way.x>0.),west);
    let on=vec2(select(there.x,1.-there.z,west),there.y);
    var open=wall_open(side,on);
    if dull>0. {
        let long=vec2(0.,2.*dull*dull*min(far.x,far.z)/(hi.y-lo.y));
        open=.4*open+.3*(wall_open(side,on+long)+wall_open(side,on-long));
    }
    // No window reaches the corner, where the next wall begins.
    open=smoothstep(.15*(1.-dull),.65+.35*dull,open)*smoothstep(.0,.06,min(on.x,1.-on.x));
    // The eye is used to the room, and it is far brighter there.
    let outside=climate.haze.rgb*mix(vec3(.60,.70,.45),vec3(2.8),smoothstep(-.02,.16,way.y));
    return mix(walls,outside,open);
}
// How much a pane mirrors: both of its faces do, and in a street more than they
// would, since the picture has no light brighter than white.
fn sheen(facing:f32,more:f32)->f32{
    let once=.04+.96*pow(1.-facing,5.);
    return min(more*2.*once/(1.+once),1.35);
}
// What a pane mirrors in a street: the houses on its other side, and the sky
// over their roofs. On something bent (1) their edges and windows run together.
fn across(ray:vec3<f32>,bent:f32)->vec3<f32>{
    let flat_=max(length(ray.xz),1.e-4);
    let turn=atan2(ray.x,ray.z)*5.;
    let house=mix(roll(vec3(floor(turn),1.,2.)),vec3(.5),.85*bent);
    let up=ray.y/flat_;
    let top=.42+.35*house.x;
    let day=.06+.55*climate.sun.w;
    // In a street that lies in shade one sees the sunny side in the windows.
    let sunny=climate.solar.rgb*climate.solar.w*max(-dot(ray.xz,climate.sun.xz)/flat_,0.);
    let wall=mix(vec3(.260,.170,.125),vec3(.400,.350,.270),house.y)*(day+.9*sunny);
    let holes=max(smoothstep(.16,.24,abs(fract(turn*3.)-.5)),smoothstep(.20,.30,abs(fract(up*5.)-.5)));
    let front=mix(wall*.55,wall,max(max(holes,step(up,.02)),bent));
    let ground=vec3(.200,.195,.185)*day;
    let below=mix(ground,front,smoothstep(-.02-.1*bent,.0,up));
    let soft=.01+.09*bent;
    return mix(below,overhead(ray),smoothstep(top-soft,top+soft,up));
}

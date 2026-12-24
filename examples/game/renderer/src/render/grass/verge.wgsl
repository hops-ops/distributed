// Full signed room addresses, decoded only after finding the cell within
// the rebased draw window. Texture grain still uses the periodic UV lattice.
struct VergePoint {
    room:vec2<i32>,
    local:vec2<f32>,
};

fn verge_point(position:vec2<f32>)->VergePoint {
    let metres=position+20.;
    let relative=floor(metres/40.);
    let focus=bitcast<vec2<i32>>(vec2(verge_data[0],verge_data[1]));
    return VergePoint(focus+vec2<i32>(relative),(metres-relative*40.)*2.);
}

fn verge_page(room:vec2<i32>)->u32 {
    let slot=bitcast<vec2<u32>>(room)&vec2(7u);
    let at=4u+1940u*(slot.x+8u*slot.y);
    let generation=verge_data[at+3u];
    if generation==0u || generation!=verge_data[3] || verge_data[at+2u]!=verge_data[2] ||
        any(vec2(verge_data[at],verge_data[at+1u])!=bitcast<vec2<u32>>(room)) {
        return 0u;
    }
    return at+4u;
}

fn verge_byte(page:u32,i:u32)->u32 {
    let word=verge_data[page+(i>>2u)];
    return (word>>((i&3u)*8u))&255u;
}

fn verge_core(page:u32,local:vec2<f32>)->u32 {
    if page==0u { return 0u; }
    let tile=min(vec2<u32>(local),vec2(79u))+4u;
    return verge_byte(page,tile.x+88u*tile.y);
}

fn verge_apron(page:u32,local:vec2<f32>)->f32 {
    if page==0u { return 0.; }
    let p=clamp(local+3.5,vec2(0.),vec2(87.));
    let tile=min(vec2<u32>(p),vec2(86u));
    let i=tile.x+88u*tile.y;
    let f=p-vec2<f32>(tile);
    let a=mix(f32(verge_byte(page,i)),f32(verge_byte(page,i+1u)),f.x);
    let b=mix(f32(verge_byte(page,i+88u)),f32(verge_byte(page,i+89u)),f.x);
    return mix(a,b,f.y)*(1./255.);
}

fn verge_side(local:vec2<f32>)->vec2<i32> {
    // Only the outer 1.75 m can see a neighbor's finite apron. The
    // last sample of the four-tile pad is empty, so seams meet smoothly.
    return select(vec2(0),vec2(-1),local<vec2(3.5))+
        select(vec2(0),vec2(1),local>vec2(76.5));
}

fn verge_profile(point:VergePoint,page:u32,side:vec2<i32>)->f32 {
    var value=verge_apron(page,point.local);
    if side.x!=0 {
        let offset=vec2(side.x,0);
        value=max(value,verge_apron(verge_page(point.room+offset),point.local-vec2<f32>(offset)*80.));
    }
    if side.y!=0 {
        let offset=vec2(0,side.y);
        value=max(value,verge_apron(verge_page(point.room+offset),point.local-vec2<f32>(offset)*80.));
    }
    if all(side!=vec2(0)) {
        value=max(value,verge_apron(verge_page(point.room+side),point.local-vec2<f32>(side)*80.));
    }
    return value;
}

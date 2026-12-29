// Solve once per candidate, then draw only the surviving stems.
@group(0) @binding(1) var<uniform> turf:GrassFrame;
@group(0) @binding(2) var<storage,read> burn_data:array<u32>;
@group(0) @binding(3) var<storage,read> meadow:array<vec2<u32>>;
@group(0) @binding(4) var<storage,read> patches:array<u32>;
@group(0) @binding(5) var<storage,read> footprints:array<u32>;
@group(0) @binding(6) var<storage,read_write> stems:array<Blade>;
@group(0) @binding(7) var<storage,read> verge_data:array<u32>;
struct DrawIndexed {
    indices: u32, instances: atomic<u32>, first_index: u32,
    base_vertex: i32, first_instance: u32,
}
@group(0) @binding(8) var<storage,read_write> draws:array<DrawIndexed,5>;

fn impression(p:vec2<f32>) -> vec3<f32> {
    if turf.contact.z<=0. {return vec3(0.);}
    let coord = (p-turf.contact.xy)*turf.contact.z;
    if any(coord<vec2(0.)) || any(coord>=vec2(127.)) { return vec3(0.); }
    let f = fract(coord);
    let i = u32(coord.y)*128u + u32(coord.x);
    let near = mix(unpack4x8snorm(footprints[i]),unpack4x8snorm(footprints[i+1u]),f.x);
    let far = mix(unpack4x8snorm(footprints[i+128u]),unpack4x8snorm(footprints[i+129u]),f.x);
    return mix(near,far,f.y).xyz;
}

// A tile can straddle the near corners of the view. Test each bent ribbon
// before shading it. Its centreline stays between root and tip in XZ.
// The bow adds at most .34*t*(1-t) of horizontal reach to Y, and lateral
// width can grow by up to .52 under the grazing-angle correction.
fn outside(root:vec3<f32>,tip:vec3<f32>,width:f32)->bool {
    let bow = vec3(0.,.085*length(tip.xz),0.);
    let center = vec4(root + .5*(tip+bow),1.);
    let extent = .5*(abs(tip)+bow);
    for (var i=0u;i<4u;i++) {
        let plane = turf.sides[i];
        let farthest = dot(plane,center) + dot(abs(plane.xyz),extent);
        if farthest < -1.53*width-.001 {return true;}
    }
    return false;
}

// Whether a place, from the corner of a room (m), is mown.
fn is_mown(room:GrassRoom,p:vec2<f32>)->bool {
    return all(p>40.*unpack2x16unorm(room.planting.z)) && all(p<40.*unpack2x16unorm(room.planting.w));
}

// A stem can start beside a paw and still cross it halfway to the
// flower. Lay it outwards from the root while that foot bears weight.
fn part_stem(root:vec3<f32>,tip:vec3<f32>,grade:vec2<f32>,height:f32)->vec3<f32> {
    let animal=climate.companions[0].center;
    let guide=climate.companions[0].guide;
    let delta=(root-animal.xyz)/animal.w;
    let reach=height/animal.w;
    if dot(delta.xz,delta.xz)>(.85+reach)*(.85+reach) {return tip;}
    let along=guide.xy*vec2(1.,-1.);
    let across=guide.yx;
    let origin=vec2(dot(delta.xz,along),dot(delta.xz,across));
    let end=vec2(dot(tip.xz,along),dot(tip.xz,across))/animal.w;
    let inverse=1./max(.0001,dot(end,end));
    let ground=climate.companions[0].floor;
    var load=rest_load(origin,ground)*(1.-smoothstep(.06,.31,abs(dot(ground.xy,origin)-delta.y)));
    for(var j=0u;j<4u;j++){
        let pad=climate.companions[0].pads[j];
        let offset=origin-pad.xz;
        let t=saturate(-dot(offset,end)*inverse);
        // A stem rooted beside the paw may already point clear.
        let distance=length(offset+max(t,.33)*end);
        let down=pad.w*(1.-smoothstep(.06,.31,abs(pad.y-delta.y)));
        load=max(load,down*(1.-smoothstep(.072,.154,distance)));
    }
    let strength=load*ground.w;
    if strength==0. {return tip;}
    let axis=clamp(origin.x,-.21,.204);
    let away=delta.xz-along*axis;
    let push=away/max(.065,length(away));
    let flat=min(height*.85,length(tip)*.68)*push;
    let rise=min(.31*height,clamp(tip.y,.041*animal.w,.069*animal.w));
    let y=rise+dot(flat,grade);
    let spread=vec3(flat.x,y,flat.y);
    let aim=spread*min(1.,height/max(.001,length(spread)));
    // Let a reversing stem rise a little through the turn. Blending
    // opposite directions in the ground plane would hide the flower.
    let arc=length(tip.xz-aim.xz)*strength*(1.-strength);
    let bend=mix(tip,aim,strength)+vec3(0.,.42*arc,0.);
    return bend*min(1.,height/max(.001,length(bend)));
}

fn grow(id:u32, batch:u32) -> Blade {
    let page = batch >> 24u;
    let tile = (batch >> 16u) & 255u;
    let index = (batch & 0xffc0u) + (id & 63u);
    let room = turf.rooms[page];
    let key = grass_hash(room.planting.x ^ (tile * 2891336453u));
    let offset = grass_offset(index,key);
    let xy = (vec2<f32>(vec2(tile%16u,tile/16u)) + offset) * 2.5;
    let coord = xy * 2.;
    let cell = min(vec2<u32>(coord),vec2(79u));
    let base = page*6561u + cell.x + cell.y*81u;
    let a = meadow[base];
    let b = meadow[base+1u];
    let c = meadow[base+81u];
    let d = meadow[base+82u];
    let h = bitcast<vec4<f32>>(vec4(a.x,b.x,c.x,d.x));
    if any(h < vec4(-100.)) { return Blade(); }
    let f = coord - vec2<f32>(cell);
    // Same diagonal and linear planes as Heightfield::triangle_plane.
    let slope = select(vec2(h.w-h.z,h.z-h.x),vec2(h.y-h.x,h.w-h.y),f.x>f.y);
    let ground = h.x + dot(f,slope);
    let uv = xy/40.;
    let water = mix(mix(room.levels.x,room.levels.y,uv.x),mix(room.levels.z,room.levels.w,uv.x),uv.y);
    if ground <= water + .018 { return Blade(); }
    let xz = room.origin.xy + (xy-20.)*vec2(1.,-1.);
    let root = vec3(xz.x,ground,xz.y);
    let distance = length(turf.eye.xyz-root);
    let curve = turf.density;
    if distance>=curve.w { return Blade(); }
    let phase = room.origin.zw + xy;
    let road = verge_point(xz*vec2(1.,-1.));
    let road_page = verge_page(road.room);
    let road_tile = verge_core(road_page,road.local);
    if road_tile==255u { return Blade(); }
    let rate = 1./(1.+pow(distance/curve.y,curve.z));
    let ta=unpack4x8unorm(a.y);
    let tb=unpack4x8unorm(b.y);
    let tc=unpack4x8unorm(c.y);
    let td=unpack4x8unorm(d.y);
    var traits = mix(mix(ta,tb,f.x),mix(tc,td,f.x),f.y);
    let world = phase/1280.;
    var shoulder=0.;
    let side=verge_side(road.local);
    if (road_tile>0u || any(side!=vec2(0))) && traits.x>0. {
        shoulder=smoothstep(.12,.86,verge_profile(road,road_page,side));
        // Zero neighboring meadow vertices represent excluded roots.
        // Preserve blade body at surviving verge roots and thin the
        // stand using clustered density below instead of height alone.
        let corners=step(vec4(.001),vec4(ta.x,tb.x,tc.x,td.x));
        let support=mix(mix(corners.x,corners.y,f.x),mix(corners.z,corners.w,f.x),f.y);
        traits/=mix(1.,max(.27,support),shoulder);
    }
    var growth = traits.x * smoothstep(.018,.075,ground-water);
    let warnings = select(0u,turf.warning_count,(batch & 1u)!=0u);
    for (var n=0u;n<warnings;n++) {
        let disc=turf.warnings[n];
        let outside=length(xz-disc.xy)-disc.z;
        // Keep the entire outer ring in view and feather the verge into
        // the undisturbed stand. Fading after impact restores the same roots.
        let border = smoothstep(0.,.82*turf.contact.w,outside);
        growth *= mix(1.,border,disc.w);
    }
    if shoulder>0. {
        let edge_clump=grass_noise(world,5304u);
        let uneven=smoothstep(.29,.69,edge_clump+.48*(grass_noise(world,1753u)-.5));
        growth*=mix(1.,mix(.018,1.37,uneven),shoulder);
    }
    // A mower leaves a lawn short and even. Its leaves are narrow, and stand close
    // together near the eye, as crowd() in grass.rs has it.
    let mown = is_mown(room,xy);
    let crowd = select(1.,1.+3./(1.+distance*distance/16.),mown);
    let count = 6.25 * curve.x * growth * rate * crowd;
    let rank = (f32(index)+.5)/max(count,.01);
    if rank>=1. { return Blade(); }
    let bunch = grass_noise(world,2048u);
    let tuft = grass_noise(world,5304u);
    let vigor = mix(smoothstep(.07,.93,bunch*.63+tuft*.37),.6,select(0.,.7,mown));
    // Break up the edge of lanes. A dense central stand keeps its full
    // length while the occasional short blade strays into the verge.
    let verge = smoothstep(.03,.71,growth + .32*(tuft-.5));
    let k = grass_hash(key + index * 747796405u);
    let r = unpack4x8unorm(k);
    let v = unpack4x8unorm(grass_hash(k+19783u));
    let dew = deposition(root);
    let pressed = impression(xz);
    var fire = 0.;
    var heat = 0.;
    if burn_data[0]!=0u {
        let burn = fire_ground(phase,(bunch-.5)*.8,(tuft-.5)*.6);
        fire = burn.x;
        heat = burn.y;
    }
    let thickness = (1.-smoothstep(.72,1.,rank))*(1.-smoothstep(.76*curve.w,curve.w,distance));
    let live = thickness*(1.-smoothstep(.13,.79,fire))*(1.-smoothstep(.36,1.03,dew.x)*.93);
    if live<.015 { return Blade(); }
    // Snow presses most of a meadow down. Tufts and single stalks stand out of it.
    let buried = smoothstep(.15,.55,dew.x);
    if buried*(1.18-.62*smoothstep(.35,.80,tuft)) > v.w { return Blade(); }
    let stand = saturate(traits.zw);
    let canopy = grass_canopy(world,stand,ground-water,dew.y,climate.grass,vigor);
    let clump = mix(canopy.clump,.5,select(0.,.7,mown));
    let form = grass_form(room.planting.y,stand.x,stand.y,clump,tuft,v.y);
    let fine = form==1u;
    let oat = form==2u;
    // The same stems dry first at every density and level of detail.
    // Narrow the transition for nearly all-green or all-straw patches.
    // What frost has bitten is straw.
    let share = mix(canopy.cured,.96,buried);
    let band = clamp(min(share,1.-share),.001,.06);
    let order = (255.*v.z+.5)/256.;
    let cured = smoothstep(1.-band,1.+band,order+share);
    let dry = max(cured,grass_bleaching(canopy,v.z))*select(1.,.4,mown);
    // A flowering culm always occupies the first lane of a workgroup, and a
    // small flower the first of either half. Those stand in drifts, mostly of
    // one kind: buttercups where it is moist, daisies and clover where not.
    // Poppies have fields of their own, with cornflowers in between.
    let ripe = select(climate.grass.w*(1.-dew.x)*(1.-.89*shoulder),0.,mown || (index & 31u)!=0u);
    let field = grass_noise(world,29u)+.14*(r.y-.5);
    let drift = max(smoothstep(.16,.56,.75*grass_noise(world,131u)+.25*tuft),1.8*smoothstep(.54,.66,field));
    let bloom = 1.-v.w < ripe*drift*(1.-.7*stand.x)*(1.-.3*stand.y)*(1.-.8*climate.grass.y) && fire<.05;
    let kind = grass_noise(world,47u)+.30*(r.y-.5)-.14*stand.y;
    let stalk = bloom || ((index & 32u)==0u && v.w < ripe*(.045+.38*clump));
    let flower = select(3u+u32(kind>.44)+u32(kind>.58),6u+u32(v.x>.7),field>.58);
    let head = select(form,flower,bloom);
    let tall = smoothstep(.87,1.,r.x) * .28 * (1.-shoulder);
    let scale = select(select(1.,.61+.44*vigor,fine),1.18,oat);
    var length_m = scale * traits.y * select(.70+.49*r.x+tall,select(1.49+.32*r.x,1.36+.3*r.x,bloom),stalk) * (.62+.58*vigor+.20*clump) * (.53+.47*verge)
        * (1.-min(.34,.70*canopy.litter)) * turf.contact.w * mix(.44,1.,sqrt(live)) * mix(1.,.36+.51*smoothstep(.27,.84,tuft),shoulder);
    if mown {length_m=LAWN*(.8+.3*r.x)*turf.contact.w*mix(.44,1.,sqrt(live));}
    let turns = fract(r.y+.0035*v.y);
    let angle = turns*6.2831853;
    let away = vec2(cos(angle),sin(angle));
    let angle2 = bunch*8. + 3.6*tuft;
    let tuftDir = vec2(cos(angle2),sin(angle2));
    let breeze = grass_wind(vec2(world.x,1.-world.y),climate.wind,climate.field.x,
        r.w,clamp(.32+climate.field.y*1.24,0.,1.46)*turf.eye.w);
    let lay = smoothstep(.02,.79,pressed.z);
    let flex = select(select(1.,.72,fine),1.24,oat);
    let spread = select(away*(.12+.45*r.z) + tuftDir*.22, away*.15+tuftDir*.38, fine);
    // Some old stems lodge together under the next flush of growth.
    // Keep flowering stalks upright so the ear stays on its tangent.
    let lodging = select(dry*smoothstep(.64,1.,v.x + canopy.litter*.48),0.,stalk || mown);
    let natural = (spread * select(1.,.36,stalk) + breeze*(.75+.43*v.y)*(1.-.19*cured))*flex
        + tuftDir*.75*lodging + away*(.23*dry*v.y);
    let bend = mix(natural,pressed.xy/max(.17,pressed.z)+natural*.12,lay);
    let stretch = min(length(bend),.975);
    let reach = bend*(stretch/max(length(bend),.001));
    let rise = (1.-.59*stretch*stretch)*(1.-.61*lay)*(1.-.29*dew.x)*(1.-.57*lodging);
    var offset3 = vec3(reach.x,rise,reach.y)*length_m;
    // Lower only the blades that stand between the camera and the local
    // animal. Leave the roots, warnings and persistent tracks alone.
    let guide = climate.companions[0].guide;
    if guide.z<0. && distance<13. {
        let animal = climate.companions[0].center;
        let axis = turf.eye.xz-animal.xz;
        let delta = root.xz+.55*offset3.xz-animal.xz;
        let t = saturate(dot(delta,axis)/max(.001,dot(axis,axis)));
        let width_m = (.39+.22*animal.w)*(1.-.42*t);
        // Include the muzzle and tail base when the pet is side on.
        let heading = guide.xy*vec2(1.,-1.);
        let cross_ray = delta-t*axis;
        let along = clamp(dot(cross_ray,heading),-.43*animal.w,.66*animal.w);
        let side = length(cross_ray-heading*along*(1.-t));
        let near = 1.-smoothstep(6.,11.,length(axis));
        let part = near*(1.-smoothstep(.44*width_m,width_m,side));
        let ankle = select(.185,.107,guide.z< -1.);
        let low = mix(animal.y+ankle*animal.w,turf.eye.y-.11,t)-root.y;
        offset3.y = mix(offset3.y,clamp(low,.06*offset3.y,offset3.y),part);
        if stalk && near>0. && turf.contact.z>0. {
            let bent=part_stem(root,offset3,slope*vec2(2.,-2.),length_m);
            offset3=mix(offset3,bent,near);
        }
    }
    let breadth = select(select(1.,.69,fine),1.34,oat);
    let leaf = (.0073+.010*v.x)*breadth*mix(.79,1.19,clump)*(1.-.21*shoulder)*(1.-.14*dry);
    // Negative width identifies a flowering stem to both draw batches.
    let width = select(leaf*select(1.,.32,mown),-.0029,stalk)
        * min(5.6,inverseSqrt(rate*select(1.,.25*crowd,mown))) * sqrt(live);
    // Keep stalks whose ears or windblown chaff can enter from off screen.
    let foot = root-vec3(0.,.013,0.);
    if !stalk && outside(foot,offset3,width) {return Blade();}
    var tint = grass_green(stand.y,vigor,.72*r.w+.28*clump);
    tint *= mix(vec3(.66,.76,.72),vec3(1.21,1.10,1.0),clump);
    if fine { tint = mix(tint,tint*vec3(.95,.98,1.)+vec3(.020,.020,.016),1.-stand.x*.75); }
    if oat { tint *= vec3(.80,.94,.96); }
    if mown {
        // The mower lays the grass away from the eye in one row and towards it in the next.
        let row = select(-1.,1.,fract(xy.x*.9)<.5);
        tint = mix(tint,vec3(.25,.37,.13),.7)*(1.+.07*row);
    }
    tint = regional_color(tint,climate.region_canopy.xyz,.72);
    // A canopy dye or the blue cast of woodland oats must never turn
    // bleached stems green again. Wet straw still darkens in the rain.
    let fibre = grass_straw(r.w,.76*clump+.24*tuft);
    tint = mix(tint,fibre,grass_straw_tint(dry));
    if stalk && !bloom { tint = mix(tint,fibre,.68); }
    tint *= (1.-dew.y*.23)*(1.-.78*fire)*(.79+.36*v.y);
    // Snow stays on what bends over. The rest is bleached.
    tint = mix(tint,.55*tint+vec3(.215,.165,.100),buried);
    tint = mix(tint,vec3(.80,.85,.93),buried*step(1.-.55*smoothstep(.25,.75,stretch),r.y));
    if heat > .015 {
        // Dry to straw and catch reflected light while the moving edge
        // shortens the blade. A cold scar never lights regrowth.
        let lit = smoothstep(.012,.64,heat);
        tint = mix(tint,vec3(.82,.28,.035)*(.60+.78*tuft),lit);
    }
    let twist = select((v.z-.5)*2.2*flex,f32(head),stalk);
    let surface = dry*(1.-dew.x*dew.x)*(1.-smoothstep(.015,.64,heat));
    return Blade(vec4(foot,width),
        vec4(offset3,twist),tint,pack2x16unorm(vec2(turns,surface)));
}

// Pack each tile block in lane order. One global reservation per nonempty
// block avoids thousands of threads contending for the same draw count.
var<workgroup> occupied:array<atomic<u32>,2>;
var<workgroup> first:u32;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) invocation:vec3<u32>) {
    let id = invocation.x;
    let lane = id & 63u;
    let batch = patches[id >> 6u];
    let level = (batch >> 1u) & 3u;
    let blade = grow(id,batch);
    let bit = 1u << (lane & 31u);
    let alive = blade.root.w != 0.;
    if alive { atomicOr(&occupied[lane >> 5u], bit); }
    workgroupBarrier();
    let low = atomicLoad(&occupied[0]);
    let high = atomicLoad(&occupied[1]);
    if lane==0u {
        let count = countOneBits(low) + countOneBits(high);
        if count>0u {
            first = turf.starts[level] + atomicAdd(&draws[level].instances,count);
        }
    }
    // Only the first lane of either half can grow a head.
    if blade.root.w<0. && level<2u {
        let head = atomicAdd(&draws[4].instances,1u);
        stems[arrayLength(&stems)-1u-head] = blade;
    }
    workgroupBarrier();
    if alive {
        let prefix = bit - 1u;
        let rank = select(countOneBits(low & prefix), countOneBits(low) + countOneBits(high & prefix), lane>=32u);
        stems[first + rank] = blade;
    }
}

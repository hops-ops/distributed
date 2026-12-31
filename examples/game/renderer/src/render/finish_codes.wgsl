// One draw covers the entire room. The four regional stones and seven
// surface types use independent mip chains, even where different inlays meet.
@group(1) @binding(2) var<storage,read> growth_cells:array<vec2<f32>>;
@group(1) @binding(4) var pigment_layers:texture_2d_array<f32>;
@group(1) @binding(5) var pigment_sampler:sampler;
@group(1) @binding(6) var relief_layers:texture_2d_array<f32>;
@group(1) @binding(7) var relief_sampler:sampler;
@group(1) @binding(8) var mineral_face:texture_2d<f32>;
@group(1) @binding(9) var mineral_sampler:sampler;
var<private> craft_detail:vec4<f32>;
var<private> craft_normal:vec3<f32>;
var<private> window_pixel:f32;
// How wet paving is, and how much water stands on it.
var<private> film:vec2<f32>;
var<private> film_tilt:vec2<f32>;

const PAVEMENT:i32=32;
const GROWTH:i32=64;
var<private> growth_light:vec3<f32>;

// Height and slope of the living pattern, `q` in metres. The tile spans 2.5 m,
// so it runs on across the walls between 40 m rooms.
fn growth(q:vec2<f32>)->vec3<f32>{
    let p=q*102.4;
    let i=vec2<i32>(floor(p));
    let f=fract(p)-.5;
    let wx=vec3(.5*(.5-f.x)*(.5-f.x),.75-f.x*f.x,.5*(.5+f.x)*(.5+f.x));
    let wy=vec3(.5*(.5-f.y)*(.5-f.y),.75-f.y*f.y,.5*(.5+f.y)*(.5+f.y));
    let dx=vec3(f.x-.5,-2.*f.x,f.x+.5);
    let dy=vec3(f.y-.5,-2.*f.y,f.y+.5);
    var sum=vec3(0.);
    for(var y=0;y<3;y++){
        for(var x=0;x<3;x++){
            let c=(i+vec2(x,y)-1)&vec2(255);
            let v=growth_cells[c.x+c.y*256].y;
            sum+=v*vec3(wx[x]*wy[y],dx[x]*wy[y],wx[x]*dy[y]);
        }
    }
    return vec3(sum.x,sum.yz*102.4);
}
fn finish_code(s:VertexOut)->i32{return i32(round(s.color.a))-1;}
fn pavement(s:VertexOut)->bool{return (finish_code(s)&PAVEMENT)!=0;}
fn fresh_rock(s:VertexOut,id:i32,paved:bool)->bool{return id==4 && !paved && s.uv1.x<0.;}
fn raw_craft(s:VertexOut)->i32{
    let code=finish_code(s);
    if (code&CITY)!=0 && (code&PAVEMENT)==0 {
        return select(5,9,(code&31)>=24);
    }
    return code&~(PAVEMENT|GROWTH|CITY);
}
fn craft(s:VertexOut)->i32{
    let id=raw_craft(s);
    return select(id,id-13,id>=13);
}
fn use_finish(s:VertexOut,id:i32)->bool{
    return id<4 && u.custom[0].x>.5 && (u.custom[0].z<.5 || raw_craft(s)>=13);
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn stone_surface(vertex:VertexOut)->VertexOut {
    var s=vertex;
    let data=shadow_payload(s);
    s.color=vec4(data.xyz,data.w*1024.);
    return s;
}

// Both passes open the same sight line. A wider cut in the software
// renderer would remove a rug or the ramp under a companion's feet.
fn masonry_hidden(s:VertexOut,paved:bool)->bool {
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    var occlusion_mask=sight_fog(s);
    if !paved {
        if climate.house[1].w<0. {
            // Only remove what's between the camera and the player. Feet,
            // rugs and lower flights must remain opaque on every storey.
            let v=s.view_position;
            let depth=climate.edge.z+v.z;
            if climate.edge.z>.25 && s.position.y>climate.house[1].z+.13 {
                let cut=1.-smoothstep(1.27,1.57,length(v.xy*vec2(1.17,1.)));
                let near=1.-smoothstep(.27,.49,-v.z);
                occlusion_mask=max(occlusion_mask,max(near,cut*smoothstep(.12,.43,depth)));
            }
        } else {
            // The ordinary foreground fade is wider than a close orbit.
            // Preserve the ramp below the paws. Remove obstructions
            // only above the support and in front of the animal.
            let pet=climate.companions[0].center;
            if climate.companions[0].guide.z < -1.5 && pet.w>0. {
                let v=s.view_position;
                let axis=climate.companions[0].guide;
                let aim=pet.xyz+vec3(0.,(.51+axis.w)*pet.w,0.);
                let view=(u.view*vec4(aim,1.)).xyz;
                let depth=(v.z-view.z)/pet.w;
                let elevation=(s.position.y-pet.y)/pet.w;
                let above=smoothstep(.12,.187,elevation);
                let hide=above*smoothstep(.158,.276,depth);
                let near=1.-smoothstep(.142,.224,-v.z);
                occlusion_mask=max(occlusion_mask,max(near,hide));
            } else {
                occlusion_mask=sight_mask(s.uv2,s.uv1.y,s);
            }
        }
    }
    return dither<occlusion_mask;
}

fn interior_stock(code:i32)->bool {
    return (code&CITY)!=0 && (code&PAVEMENT)==0 && (code&31)<=24;
}

fn masonry_deposition(s:VertexOut)->vec2f {
    // Even a shop off camera has a roof over its stock.
    if interior_stock(finish_code(s)) {return vec2f(0.);}
    return deposition(s.position);
}

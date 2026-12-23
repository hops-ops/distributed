// The cut bed, bank and shore history share a water datum. All texture
// frequencies wrap on the 32-room phase lattice, including negative rooms.
@group(1) @binding(2) var<storage,read> burn_data:array<u32>;
@group(1) @binding(3) var gravel_map:texture_2d<f32>;
@group(1) @binding(4) var gravel_sampler:sampler;
@group(1) @binding(5) var land_colors:texture_2d_array<f32>;
@group(1) @binding(6) var land_color_sampler:sampler;
@group(1) @binding(7) var land_shapes:texture_2d_array<f32>;
@group(1) @binding(8) var land_shape_sampler:sampler;
var<private> regional_soil:vec4<f32>;
var<private> cinders:vec2<f32>;
var<private> soil_weather:vec2<f32>;

// A cell can be part river, part hillside. Centre each irregular patch
// on the dry fuel point, then join the ash across adjacent cells. Fetch
// the wrapped address but measure distance in unwrapped metres so even
// the -1/0 room transition samples the other side of the fire.
fn fire_ground(p:vec2<f32>,grain:f32,drift:f32)->vec2<f32>{
    let seed=floor(p*.25);
    var cover=vec2(0.);
    for(var dy=-1;dy<=1;dy++){
        for(var dx=-1;dx<=1;dx++){
            let index=vec2<i32>(seed)+vec2(dx,dy);
            let wrapped=((index%320)+320)%320;
            let room=wrapped/10;
            let tile=burn_data[1u+u32(room.y*32+room.x)];
            if tile==0u {continue;}
            let local=wrapped%10;
            let word=burn_data[tile+u32(local.y*10+local.x)];
            if word==0u {continue;}
            let item=unpack4x8unorm(word);
            let delta=p-(vec2<f32>(index)+item.xy)*4.;
            let distance=length(delta);
            // The radii remain below the four-metre lookup reach, even
            // at the roughest edge or when a tree sits astride a boundary.
            let radius=clamp(2.29+.74*drift+grain*.83,.93,3.08);
            let scar=max(item.z,item.w*.72);
            let amount=scar*(1.-smoothstep(.33*radius,radius+.67,distance));
            let coal=item.w*(1.-smoothstep(.26,radius*.83,distance));
            cover=max(cover,vec2(amount,coal));
        }
    }
    return cover;
}
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{return p;}

fn river_mix(s:VertexOut)->vec4<f32>{
    let p=s.uv1*40.;
    let gravel=textureSample(gravel_map,gravel_sampler,p*.625);
    let chips=textureSample(gravel_map,gravel_sampler,p.yx*1.375+vec2(.52,.14));
    let layer=select(gravel,chips.yxzw,chips.z>gravel.z*1.54+.12);
    return layer;
}
fn riparian_at(s:VertexOut,h:f32)->f32{
    // Dry mineral deposits extend higher on vertical cut banks.
    let steep=1.-smoothstep(.64,.98,s.local_normal.y);
    return 1.-smoothstep(.024,.213+.152*steep,h);
}
fn riparian(s:VertexOut)->f32{
    return riparian_at(s,s.position.y-climate.ground.w-water_stage(s.uv1).x);
}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let p=s.uv1*40.;
    let detail=1.-smoothstep(9.,32.,length(s.view_position));
    let soil=textureSample(color_map,color_sampler,p.yx*.675+vec2(.35,.07)).r;
    let fine=textureSample(color_map,color_sampler,p*1.75).r;
    let grain=clamp(soil*.53+fine*.47,.6,1.);
    let warp=textureSample(color_map,color_sampler,p*.075).r;
    let streak=sin(dot(p,vec2(.785398,1.570796)))+sin(dot(p,vec2(.942478,-.471239)));
    let mottling=clamp((warp-.86)*5.+.25*streak,-1.,1.);
    let bank=shore_sample(s.uv1);
    let height=s.position.y-climate.ground.w-water_stage(s.uv1).x;
    let shore=riparian_at(s,height);
    let settled=deposition(s.position);
    let wet=max(max(shore_atmospheric_wetness(s.uv1),settled.y*.84),max(bank.x*.94,shore*.52));
    // Exposed shelves lose their thin coat first, leaving wind-carved
    // drifts in the lee. The wet line follows the current pool elevation.
    let lee=smoothstep(.51,.97,s.local_normal.y+.13*dot(s.local_normal.xz,vec2(.87,-.49)));
    let drift=.14*mottling+(grain-.846)*.8+.05*streak;
    let line=smoothstep(.006,.165,height+drift*.08);
    var frost=smoothstep(.19,.89,settled.x+drift)*line*(.41+.59*lee);
    let stones=river_mix(s);
    let flecks=smoothstep(.012,.39,stones.z)*(.26+.65*shore)*smoothstep(-1.,.03,mottling+shore)*detail;
    let quartz=mix(vec3(.067,.049,.036),vec3(.55,.48,.34),stones.w);
    let detritus=vec3(.36,.254,.153)*(.55+soil*.48+.29*mottling);
    let pigment=mix(base.rgb,detritus,shore*.53);
    let occlusion=clamp(2.*stones.w,.48,1.);
    let relief=clamp(1.+detail*(grain-.857)*2.75,.56,1.29);
    let earth=mix(pigment*mix(1.,occlusion,.55*detail),quartz,flecks);
    // The marine contribution to the vertex pigment follows the static
    // saltwater survey. Draw the wet fringe at the routed water height.
    // Small random variations break up the glossy meniscus on rough ground.
    let saline=clamp(s.color.a-1.,0.,1.);
    let ridge=.047*mottling+.09*(soil-.8)+.04*(warp-.75);
    let shore_height=s.position.y-climate.ground.w;
    let pale=smoothstep(.03,.66,saline)*smoothstep(-1.32,-.24,shore_height)
        *(1.-smoothstep(.27,.62,shore_height+ridge))*smoothstep(.61,.88,s.local_normal.y);
    let swash=height+.033*mottling+.12*(grain-.86);
    let film=max(bank.x,1.-smoothstep(.01,.072,swash))*pale;
    let face=normalize(s.normal);
    let eye=normalize(-s.view_position);
    let gleam=pow(clamp(1.-abs(dot(face,eye)),0.,1.),3.);
    let wet_sky=climate.haze.rgb*film*(.08+.54*gleam)*smoothstep(-.04,.015,swash);
    var inland=earth*(1.09+.13*mottling-.33*wet)*relief;
    if climate.region_stone.w>0. {
        // The UV domain includes whole room offsets. Use 19 wraps per
        // room so the authored soil also meets exactly on shared edges.
        let at=s.uv1*19.+vec2(.43,-.19)*mottling*.13;
        let dust=textureSample(land_colors,land_color_sampler,at,22);
        regional_soil=textureSample(land_shapes,land_shape_sampler,at,22);
        let tint=regional_color(inland,climate.region_earth.rgb,.77);
        let fleck=clamp(dust.rgb*2.4+vec3(.14),vec3(.42),vec3(1.53));
        let contact=.78+.22*regional_soil.w;
        let grain_gain=mix(.91,1.14,dust.a);
        inland=tint*mix(vec3(1.),fleck*contact*grain_gain,climate.region_stone.w*.65);
    }
    // Mineral traces from the current and earlier shoreline breaks leave
    // intermittent ochre and grey bands rather than one uniform meniscus.
    // Their elevation follows the measured bank while the debris beds
    // and exposed stone vary horizontally in the physical world.
    let tide=exp(-abs(height-.085+ridge*.57)*27.);
    let high_tide=exp(-abs(shore_height-.28+ridge*1.25)*23.);
    let stains=(.29*tide+.23*high_tide)*smoothstep(-.68,.62,mottling);
    let dunes=.94+.075*mottling+.15*(grain-.75);
    let mica=smoothstep(.10,.52,stones.z)*detail*(.26+.52*(1.-wet));
    let calcite=mix(vec3(.91,.78,.55),vec3(.47,.36,.27),.40*mica+stains);
    // The surveyed ground pigment distinguishes scoured mineral patches,
    // weathered rock and sheltered turf on each foundation. Retain it in
    // the shell sand instead of painting every island the same colour.
    let substrate=clamp(s.color.rgb*1.17,vec3(.12),vec3(1.));
    let deposited=mix(calcite,substrate,.35+.20*smoothstep(-.45,.55,mottling));
    let incline=1.-smoothstep(.865,.985,s.local_normal.y);
    let weathered=incline*smoothstep(-.48,.065,shore_height)*(.35+.65*smoothstep(-.48,.48,mottling));
    let layering=sin(shore_height*38.+mottling*1.85+soil*3.1);
    let laminations=.82+.18*smoothstep(-.75,.65,layering);
    let stone=mix(substrate,vec3(.39,.34,.28),.42)*laminations;
    let shore_material=mix(deposited,stone,weathered*.82);
    let damp=clamp(1.-.38*film-.16*wet,.49,1.);
    let contact=mix(.56,1.,smoothstep(.10,.57,s.color.r));
    let beach=regional_color(shore_material,climate.region_earth.rgb,.30);
    let sand=mix(inland,beach*dunes*damp*contact+wet_sky,pale);
    // The retreating bore pins foam on an exposed bank while the liquid
    // sheet takes its remaining bubbles downstream. Let the stored film
    // and foam fade independently, breaking the metre-scale samples into
    // irregular fine patches instead of a solid white band.
    let exposed=smoothstep(-.015,.026,height);
    let bubbles=smoothstep(.86,.96,fine+.04*bank.y+.035*mottling);
    let stranded=bank.y*exposed*(.12+.88*bubbles)*.44;
    let frozen=clamp(.67*bank.y+.39*bank.z,0.,1.);
    let foam=mix(stranded,frozen,bank.w);
    var ground=mix(sand,vec3(.82,.94,.92),foam);
    if burn_data[0]!=0u && height>0. {
        // Fresh soot is black, the cooler leeward pockets retain pale ash.
        // Keep the mineral and relief detail underneath. Wet banks extinguish
        // the glowing fragments independently of the old charcoal stain.
        let grit=clamp((fine-.84)*5.,-1.,1.);
        let streaks=clamp(mottling*.63+(soil-.84)*2.4,-1.,1.);
        let burn=fire_ground(p,grit,streaks)*smoothstep(0.,.11,height);
        frost*=1.-smoothstep(.03,.35,burn.y);
        let charred=smoothstep(.035,.89,burn.x*(1.+.25*grit+.13*mottling));
        let ash=smoothstep(-.26,.84,streaks-.54*grit+.31*stones.z)*(1.-.68*burn.y);
        let carbon=mix(vec3(.035,.022,.020),vec3(.27,.25,.23),ash*.87);
        let black=carbon*relief*(.84+.14*grit+.18*stones.w)*(1.-.46*wet);
        let crust=mix(ground*vec3(.56,.37,.21),black,smoothstep(.03,.48,burn.x));
        ground=mix(ground,crust,charred*.96);
        let pulse=.71+.29*sin(climate.field.x*4.8+21.*soil+streaks*4.);
        let cracks=1.-smoothstep(.008,.09,abs(soil-fine-.076));
        let coal=burn.y*burn.y*(.022+cracks*cracks*smoothstep(.14,.71,grit)*1.7);
        cinders=vec2(charred,coal*pulse*(1.-wet)*detail);
    }
    soil_weather=vec2(frost,wet);
    let powder=mix(vec3(.46,.61,.76),vec3(.85,.91,.97),.29+.63*lee)
        *(.77+.16*relief+.09*drift);
    return vec4(mix(ground,powder,frost*.92),1.);
}

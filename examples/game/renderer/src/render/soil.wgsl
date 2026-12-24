// The cut bed, bank and shore history share a water datum. All texture
// frequencies wrap on the 32-room phase lattice, including negative rooms.
@group(1) @binding(2) var<storage,read> burn_data:array<u32>;
@group(1) @binding(3) var<storage,read> verge_data:array<u32>;
@group(1) @binding(4) var gravel_map:texture_2d<f32>;
@group(1) @binding(5) var gravel_sampler:sampler;
@group(1) @binding(6) var land_colors:texture_2d_array<f32>;
@group(1) @binding(7) var land_color_sampler:sampler;
@group(1) @binding(8) var land_shapes:texture_2d_array<f32>;
@group(1) @binding(9) var land_shape_sampler:sampler;
var<private> road_surface:vec2<f32>;
var<private> regional_soil:vec4<f32>;
var<private> cinders:vec2<f32>;
var<private> soil_weather:vec2<f32>;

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
    // A thin organic layer breaks into warm, exposed aggregate on the
    // same scale as the ground relief. Keep the biome's vertex tint.
    let mineral=smoothstep(-.40,.70,mottling+(soil-.86)*2.2);
    let loam=vec3(.126,.084,.050)*(1.+.22*mottling);
    let exposed_earth=mix(loam,vec3(.30,.201,.116),mineral);
    let mixed_earth=mix(pigment,exposed_earth,.16*(1.-shore)*(.52+.48*lee));
    let earth=mix(mixed_earth*mix(1.,occlusion,.55*detail),quartz,flecks);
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
    let damp_pockets=smoothstep(-.46,.78,mottling+(warp-.85)*2.8);
    let damp_variation=wet*(.84+.28*damp_pockets);
    var inland=earth*(1.09+.13*mottling-.33*damp_variation)*relief;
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
    // Across the blade fade the ground carries the same tufts. Average
    // out the individual shoots, retaining the larger patches and litter.
    // Only the green fraction of the surveyed soil can turn to thatch.
    let turf=smoothstep(.012,.114,s.color.g-.81*s.color.r)*smoothstep(.10,.34,height);
    if turf>0. {
        let canopy=grass_canopy(s.uv1/32.,s.uv2,height,settled.y,climate.grass,.5);
        let straw=mix(canopy.cured,1.,grass_straw_tint(grass_bleaching(canopy,.5)));
        let dry=mix(straw,1.,canopy.litter);
        let light=dot(inland,vec3(.24,.68,.08));
        let thatch=light*mix(vec3(1.32,.85,.35),vec3(1.66,1.15,.54),canopy.clump);
        inland=mix(inland,thatch,turf*dry*(1.-.22*detail));
    }
    // Compacted earth follows actual pavers, with a ragged loose-gravel
    // margin that blends back into the local ground under the tufts.
    // Terrain is also the joint under every paver. Let the water and soil
    // gradients win as the road descends to a landing.
    let behind_shore=(1.-smoothstep(.045,.67,pale))*smoothstep(.032,.275,height+ridge*.61);
    var verge=0.;
    var burnable=burn_data[0]!=0u && height>0.;
    if behind_shore>.002 || burnable {
        let point=verge_point(s.position.xz*vec2(1.,-1.));
        let page=verge_page(point.room);
        if behind_shore>.002 {
            verge=verge_profile(point,page,verge_side(point.local));
        }
        // The noisy edge of a hot verge may reach the compacted shoulder.
        // Its interpolation must never light a joint under a paving stone.
        if burnable {burnable=verge_core(page,point.local)!=255u;}
    }
    road_surface=vec2(0.);
    if verge>0. {
        let broken_edge=(.20*mottling+.71*(fine-.85)+.23*(soil-.84))*(1.-smoothstep(.62,.99,verge));
        let shoulder=smoothstep(.21,.89,verge+broken_edge)*smoothstep(.0,.34,verge)*behind_shore;
        let packed=smoothstep(.52,.95,verge);
        let crumbs=smoothstep(.045,.36,stones.z)*
            smoothstep(-.59,.55,mottling+.20*(stones.w-.48))*detail;
        let loose=mix(vec3(.167,.135,.082),vec3(.32,.26,.16),mineral);
        let compact=mix(vec3(.14,.111,.068),vec3(.205,.17,.106),mineral);
        let grit=mix(loose,compact,packed);
        let chips=mix(vec3(.169,.140,.106),vec3(.61,.49,.31),stones.w);
        let pebbles=clamp((.3+.78*crumbs)*smoothstep(.025,.24,stones.z)*detail*(1.-.18*packed),0.,1.);
        let earth_contact=mix(1.,occlusion,.43*detail);
        var shoulder_color=mix(grit*relief*earth_contact,chips,pebbles);
        let clumps=smoothstep(.34,.81,mottling+2.1*(fine-.85)+.44*warp)*
            (1.-smoothstep(.58,.95,verge))*smoothstep(.06,.28,verge);
        let moss=mix(vec3(.089,.094,.035),vec3(.173,.174,.065),mineral);
        shoulder_color=mix(shoulder_color,moss*earth_contact,clumps*(.73+.23*damp_variation));
        shoulder_color=regional_color(shoulder_color,climate.region_earth.rgb,.27);
        let settled_dust=mix(shoulder_color,inland,.15+.21*shore);
        inland=mix(inland,settled_dust*(1.-.33*damp_variation)*(1.-.30*packed),shoulder);
        road_surface=vec2(shoulder,pebbles+(.18+.17*detail)*(1.-packed));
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
    if burnable {
        // Fresh soot is black, the cooler leeward pockets retain pale ash.
        // Keep the mineral and relief detail underneath. Wet banks extinguish
        // the glowing fragments independently of the old charcoal stain.
        let grit=clamp((fine-.84)*5.,-1.,1.);
        let streaks=clamp(mottling*.63+(soil-.84)*2.4,-1.,1.);
        let burn=fire_ground(p,grit,streaks)*smoothstep(0.,.11,height);
        if any(burn.xyz>vec3(0.)) {
            frost*=1.-smoothstep(.03,.35,burn.y);
            let charred=smoothstep(.035,.89,burn.x*(1.+.25*grit+.13*mottling));
            let ash=smoothstep(-.26,.84,streaks-.54*grit+.31*stones.z)*(1.-.68*burn.y);
            let carbon=mix(vec3(.035,.022,.020),vec3(.27,.25,.23),ash*.87);
            // Integer cycles across the 1280 m wrapped texture domain.
            let flakes=.50+.50*sin(14.20098054*p.x+12.30129873*p.y+9.3*mottling+3.5*grit);
            let rubble=mix(1.,.82+.36*flakes,burn.w);
            let black=carbon*relief*(.84+.14*grit+.18*stones.w)*(1.-.46*wet)*rubble;
            let crust=mix(ground*vec3(.56,.37,.21),black,smoothstep(.03,.48,burn.x));
            ground=mix(ground,crust,charred*.96);
            let pulse=.71+.29*sin(climate.field.x*4.8+21.*soil+streaks*4.);
            let cracks=1.-smoothstep(.008,.09,abs(soil-fine-.076));
            let warmth=smoothstep(.36,.88,burn.y);
            let firelight=burn.z*burn.z;
            let coal_legacy=firelight*(.073+cracks*cracks*smoothstep(.07,.71,grit)*1.96);
            // Oxidation lingers in narrow pockets as the gas front recedes.
            // Let the points shrink into the dark ash without brightening
            // the entire spent field or turning residual heat into flame.
            let pocket=flakes*.55+grit*.32+.24*stones.w;
            let bed=.026+.077*smoothstep(.39,.85,pocket);
            let incandescence=smoothstep(.004,.22,burn.z);
            let ember=cracks*cracks*smoothstep(.71-.32*incandescence,1.-.24*incandescence,pocket);
            let coal_wild=warmth*bed+sqrt(burn.z)*(.035+incandescence*3.6*ember);
            let coal=mix(coal_legacy,coal_wild,burn.w);
            cinders=vec2(charred,coal*pulse*(1.-wet)*(.48+.52*detail));
        }
    }
    soil_weather=vec2(frost,wet);
    let powder=mix(vec3(.46,.61,.76),vec3(.85,.91,.97),.29+.63*lee)
        *(.77+.16*relief+.09*drift);
    return vec4(mix(ground,powder,frost*.92),1.);
}

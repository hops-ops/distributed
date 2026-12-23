fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface {
    var result=input;
    let rock=river_mix(s);
    let shore=riparian(s);
    let wet=soil_weather.y;
    let snow=soil_weather.x;
    let detail=1.-smoothstep(6.,24.,length(s.view_position));
    let n=textureSample(normal_map,normal_sampler,s.uv1.yx*27.+vec2(.35,.07)).yx*2.-1.;
    let facets=(rock.xy*2.-1.)*smoothstep(.03,.21,rock.z);
    let saline=clamp(s.color.a-1.,0.,1.);
    let steep=1.-smoothstep(.865,.985,s.local_normal.y);
    let exposed=saline*steep*smoothstep(-.48,.06,s.position.y-climate.ground.w);
    let transfer=climate.region_stone.w*(1.-.72*shore);
    let profile=mix(n,regional_soil.xy*2.-1.,transfer*.53);
    let slope=(profile*(.63-.16*exposed)+facets*(.33+.38*shore+.36*exposed))*detail;
    let offset=(u.view*vec4(slope.x,0.,-slope.y,0.)).xyz;
    result.normal=normalize(input.normal+offset*(1.-.68*snow));
    let roughness=mix(input.roughness,regional_soil.z,transfer*.56);
    result.roughness=clamp(roughness*(1.-.43*wet)-rock.z*.08+.09*exposed,.31,.96);
    let up=max(dot(result.normal,normalize(-s.view_position)),.0);
    result.emissive+=pow(1.-up,3.)*wet*climate.haze.rgb*vec3(.065,.094,.13);
    result.roughness=mix(result.roughness,.94,cinders.x*(1.-wet)*.88);
    result.roughness=mix(result.roughness,.88,snow);
    result.emissive+=vec3(2.2,.29,.019)*cinders.y;
    return result;
}

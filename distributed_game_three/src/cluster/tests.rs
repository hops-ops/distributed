use super::*;

fn validate(source: &str) -> naga::Module {
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    module
}

#[test]
fn shader_layout_matches_the_uploaded_header_records_and_cell_base() {
    let assignment = validate(&assignment_shader());
    assert_eq!(
        assignment.entry_points[0].workgroup_size,
        [GRID[2] as u32 + 1, 1, 1]
    );
    let query = validate(&surface_shader(3));
    for module in [assignment, query] {
        let layout = |name| {
            module
                .types
                .iter()
                .find_map(|(_, ty)| match &ty.inner {
                    naga::TypeInner::Struct { members, span }
                        if ty.name.as_deref() == Some(name) =>
                    {
                        Some((members, *span as usize))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let (grid, _) = layout("DgLightGrid");
        let (record, bytes) = layout("DgLocalLight");
        assert_eq!(bytes, LIGHT_BYTES);
        assert_eq!(grid[5].offset as usize, HEADER_BYTES);
        assert_eq!(
            grid[6].offset as usize,
            HEADER_BYTES + LIGHT_BYTES * MAX_LIGHTS
        );
        assert!(record
            .iter()
            .map(|m| m.offset)
            .eq([0, 12, 16, 28, 32, 44, 48, 56, 64, 76]));
    }
}

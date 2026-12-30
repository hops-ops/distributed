use crate::table::{RelationshipDef, RelationshipKind};

use super::binds::BindValue;
use super::evidence::QueryEvidenceNode;
use super::projection::{
    compile_aggregate, compile_object_projection, compile_page, Rows, SelectionNode,
};
use super::reads::Reads;
use super::scan::ModelScan;
use super::CompileError;

/// `<rel>_aggregate { aggregate { count } nodes { … } }` under a row of
/// `source`, which `reads` knows as `source_row`.
pub(super) fn compile_relationship_aggregate_subquery<'a>(
    source: ModelScan<'a>,
    source_row: usize,
    source_alias: &str,
    rel: &RelationshipDef,
    selection: &SelectionNode,
    binds: &mut Vec<BindValue>,
    bytes_paths: &mut Vec<String>,
    reads: &mut Reads<'a>,
    path_prefix: &str,
    depth: usize,
) -> Result<(String, QueryEvidenceNode, Rows), CompileError> {
    if matches!(rel.kind, RelationshipKind::BelongsTo) {
        return Err(CompileError::BadRequest(
            "belongs_to aggregate is not supported".into(),
        ));
    }
    let alias = format!("ta{depth}");
    let (target, link) = source.related(
        rel,
        source_row,
        source_alias,
        &alias,
        &format!("ja{depth}"),
        reads,
    )?;
    compile_aggregate(
        target,
        selection,
        &alias,
        &link,
        binds,
        bytes_paths,
        reads,
        path_prefix,
        depth,
    )
}

/// A nested relationship field under `source`'s row: one object for
/// belongs-to, a page for has-many and many-to-many.
pub(super) fn compile_relationship_subquery<'a>(
    source: ModelScan<'a>,
    source_row: usize,
    source_alias: &str,
    rel: &RelationshipDef,
    selection: &SelectionNode,
    binds: &mut Vec<BindValue>,
    bytes_paths: &mut Vec<String>,
    reads: &mut Reads<'a>,
    path_prefix: &str,
    depth: usize,
) -> Result<(String, QueryEvidenceNode, Rows), CompileError> {
    let alias = format!("t{depth}");
    let (target, link) = source.related(
        rel,
        source_row,
        source_alias,
        &alias,
        &format!("j{depth}"),
        reads,
    )?;
    if matches!(rel.kind, RelationshipKind::BelongsTo) {
        let row = reads.open(target.schema, path_prefix, false);
        let (projection, evidence, nested) = compile_object_projection(
            target,
            row,
            selection,
            &alias,
            binds,
            bytes_paths,
            reads,
            path_prefix,
            depth,
        )?;
        let rows = target.visible_rows(
            Some(row),
            &alias,
            &link,
            selection.args.get("where"),
            binds,
            reads,
            depth,
        )?;
        return Ok((
            format!("(SELECT {projection} {rows} LIMIT 1)"),
            QueryEvidenceNode::Object(evidence),
            Rows::one(nested),
        ));
    }
    let (page, evidence, rows) = compile_page(
        target,
        selection,
        &selection.args,
        &alias,
        &link,
        binds,
        bytes_paths,
        reads,
        path_prefix,
        depth,
    )?;
    Ok((
        format!("({page})"),
        QueryEvidenceNode::List(Box::new(QueryEvidenceNode::Object(evidence))),
        rows,
    ))
}

use super::*;

pub(super) fn validate_execution_limits(
    root: &CompiledRoot,
    kind: ClientRootKind,
    execution: &ClientExecutionLimits,
    document: &ClientDocument,
    position: Pos,
) -> Result<(), ClientCompileError> {
    let depth = compiled_object_depth(&root.selection, 1);
    if depth > execution.max_depth {
        return Err(source_error(
            "client.operation.depth_limit",
            format!(
                "compiled operation depth {depth} exceeds the selected service max_depth {}",
                execution.max_depth
            ),
            document,
            position,
        ));
    }

    let rows = compiled_root_rows(root, kind);
    if rows > execution.max_rows {
        return Err(source_error(
            "client.operation.row_limit",
            format!(
                "compiled operation may return {rows} rows, exceeding the selected service max_rows {}",
                execution.max_rows
            ),
            document,
            position,
        ));
    }
    Ok(())
}

pub(super) fn compiled_object_depth(selection: &CompiledObject, parent_depth: u64) -> u64 {
    selection
        .members
        .iter()
        .map(|member| {
            let field_depth = parent_depth.saturating_add(1);
            match member {
                CompiledMember::Scalar(_) => field_depth,
                CompiledMember::Branch(branch) => {
                    field_depth.max(compiled_object_depth(&branch.selection, field_depth))
                }
            }
        })
        .max()
        .unwrap_or(parent_depth)
}

/// The service's row cost ([`row_cost`]) of a compiled root: every list
/// counts its page size, so nested lists cost about the product of their
/// limits.
///
/// A literal `limit` counts as given (capped by the field's `max_limit`); an
/// absent one, or a variable whose value is unknown until run time, counts as
/// the field's `default_limit`. The service checks the actual values again
/// for every request, so this build-time check refuses only what the defaults
/// already put over budget.
pub(super) fn compiled_root_rows(root: &CompiledRoot, kind: ClientRootKind) -> u64 {
    let limit = page_limit(&root.arguments, root.coverage.as_ref());
    match kind {
        ClientRootKind::List => row_cost::page(limit, compiled_object_rows(&root.selection, limit)),
        ClientRootKind::ByPk => row_cost::one(compiled_object_rows(&root.selection, limit)),
        ClientRootKind::Aggregate => compiled_object_rows(&root.selection, limit),
    }
}

/// Rows nested under one object. `nodes_limit` is the page size of an
/// aggregate's `nodes`, which take their arguments from the aggregate field.
fn compiled_object_rows(selection: &CompiledObject, nodes_limit: u64) -> u64 {
    selection
        .members
        .iter()
        .map(|member| match member {
            CompiledMember::Scalar(_) => 0,
            CompiledMember::Branch(branch) => {
                let limit = page_limit(&branch.arguments, branch.coverage.as_ref());
                match branch.semantic {
                    CompiledBranchSemantic::Relationship => {
                        let nested = compiled_object_rows(&branch.selection, limit);
                        match branch.cardinality {
                            Cardinality::Many => row_cost::page(limit, nested),
                            Cardinality::One => row_cost::one(nested),
                        }
                    }
                    CompiledBranchSemantic::Aggregate => {
                        compiled_object_rows(&branch.selection, limit)
                    }
                    CompiledBranchSemantic::AggregateFields => 0,
                    CompiledBranchSemantic::AggregateNodes => row_cost::page(
                        nodes_limit,
                        compiled_object_rows(&branch.selection, nodes_limit),
                    ),
                }
            }
        })
        .fold(0, u64::saturating_add)
}

fn page_limit(
    arguments: &BTreeMap<String, CompiledArgument>,
    coverage: Option<&CompiledCoverage>,
) -> u64 {
    let Some(coverage) = coverage else {
        return 1;
    };
    let default = coverage.default_limit.unwrap_or(1);
    let literal = coverage
        .limit_argument
        .as_ref()
        .and_then(|name| arguments.get(name))
        .and_then(|argument| match argument {
            CompiledArgument::Literal { value, .. } => value.as_u64(),
            _ => None,
        });
    let limit = literal.unwrap_or(default);
    coverage.max_limit.map_or(limit, |max| limit.min(max))
}

pub(super) fn filter_depth_from_selection(selection_depth: usize, root_offset: usize) -> u64 {
    u64::try_from(selection_depth.saturating_sub(root_offset))
        .expect("compiler selection depth fits in u64")
}

/// Constant subtrees are folded into JSON by `compile_argument_source`.
/// Borrow either representation so each filter and order rule runs once.
#[derive(Clone, Copy)]
enum Argument<'a> {
    Literal(&'a JsonValue),
    Variable(&'a str),
    List(&'a [CompiledArgument]),
    Object(&'a BTreeMap<String, CompiledArgument>),
}

impl<'a> From<&'a CompiledArgument> for Argument<'a> {
    fn from(source: &'a CompiledArgument) -> Self {
        match source {
            CompiledArgument::Literal { value, .. } => Self::Literal(value),
            CompiledArgument::Variable(name) => Self::Variable(name),
            CompiledArgument::List(items) => Self::List(items),
            CompiledArgument::Object(fields) => Self::Object(fields),
        }
    }
}

impl<'a> Argument<'a> {
    fn fields(self) -> Option<impl Iterator<Item = (&'a String, Self)>> {
        let (json, mixed) = match self {
            Self::Literal(JsonValue::Object(fields)) => (Some(fields), None),
            Self::Object(fields) => (None, Some(fields)),
            _ => return None,
        };
        let literals = json
            .into_iter()
            .flatten()
            .map(|(name, value)| (name, Self::Literal(value)));
        let expressions = mixed
            .into_iter()
            .flatten()
            .map(|(name, value)| (name, Self::from(value)));
        Some(literals.chain(expressions))
    }

    fn items(self) -> Option<(usize, impl Iterator<Item = Self>)> {
        let (json, mixed): (&[_], &[_]) = match self {
            Self::Literal(JsonValue::Array(items)) => (items, &[]),
            Self::List(items) => (&[], items),
            _ => return None,
        };
        let items = json
            .iter()
            .map(Self::Literal)
            .chain(mixed.iter().map(Self::from));
        Some((json.len() + mixed.len(), items))
    }
}

pub(super) struct QueryArgument<'a> {
    pub(super) source: &'a CompiledArgument,
    pub(super) argument: &'a ClientArgument,
    pub(super) variables: &'a [CompiledVariable],
    pub(super) manifest: &'a ClientManifest,
    pub(super) document: &'a ClientDocument,
    pub(super) position: Pos,
}

impl QueryArgument<'_> {
    fn error(&self, code: &'static str, message: impl Into<String>) -> ClientCompileError {
        source_error(code, message, self.document, self.position)
    }

    fn variable(&self, name: &str, expected: &str) -> Result<(), ClientCompileError> {
        let variable = self
            .variables
            .iter()
            .find(|variable| variable.name == name)
            .expect("nested variable existence checked while compiling arguments");
        let expected_type = Type::new(expected).ok_or_else(|| {
            ClientCompileError::manifest(
                "client.manifest.argument_type",
                format!("invalid nested variable target type `{expected}`"),
            )
        })?;
        if variable_type_compatible(&variable.graphql_type, &expected_type) {
            return Ok(());
        }
        Err(self.error(
            "client.variable.type_mismatch",
            format!(
                "nested variable `${name}` has type `{}`; selected filter/order position requires `{expected}`",
                variable.graphql_type
            ),
        ))
    }

    pub(super) fn validate_filter(
        &self,
        model: &ClientModel,
        depth: u64,
        constraints: &mut BTreeMap<String, VariableUseConstraint>,
    ) -> Result<(), ClientCompileError> {
        self.filter(
            self.source.into(),
            model,
            &self.argument.graphql_type(),
            depth,
            constraints,
        )
    }

    fn filter(
        &self,
        source: Argument<'_>,
        model: &ClientModel,
        expected_type: &str,
        depth: u64,
        constraints: &mut BTreeMap<String, VariableUseConstraint>,
    ) -> Result<(), ClientCompileError> {
        let execution = &self.manifest.execution;
        if depth > MAX_OBJECT_DEPTH as u64 {
            return Err(self.error(
                "client.filter.safety_depth",
                format!(
                    "filter for model `{}` exceeds the compiler safety depth {MAX_OBJECT_DEPTH}",
                    model.id
                ),
            ));
        }
        if depth > execution.max_depth {
            return Err(self.error(
                "client.filter.depth_limit",
                format!(
                    "filter for model `{}` reaches semantic depth {depth}, exceeding max_depth {}",
                    model.id, execution.max_depth
                ),
            ));
        }
        match source {
            Argument::Literal(JsonValue::Null) => return Ok(()),
            Argument::Variable(name) => {
                self.variable(name, expected_type)?;
                constrain_variable(constraints, name, VariableUseConstraint::filter(depth));
                return Ok(());
            }
            _ => {}
        }
        let fields = source.fields().ok_or_else(|| {
            self.error(
                "client.filter.object_required",
                format!("filter for model `{}` must be an object or null", model.id),
            )
        })?;
        let input = &model.filter_input;
        let nested = depth.saturating_add(1);
        let mixed_filter = matches!(source, Argument::Object(_));
        for (name, value) in fields {
            match name.as_str() {
                "_and" | "_or" => self.boolean_list(name, value, model, nested, constraints)?,
                "_not" => self.filter(value, model, &input.type_name, nested, constraints)?,
                _ => {
                    if let Some(field) = input.fields.iter().find(|field| field.name == *name) {
                        self.comparison(value, model, field, mixed_filter, constraints)?;
                    } else {
                        let target = self.relationship_target(model, name)?;
                        self.filter(
                            value,
                            target,
                            &target.filter_input.type_name,
                            nested,
                            constraints,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    fn relationship_target(
        &self,
        model: &ClientModel,
        name: &str,
    ) -> Result<&ClientModel, ClientCompileError> {
        let input = model
            .filter_input
            .relationships
            .iter()
            .find(|rel| rel.field == name)
            .ok_or_else(|| {
                self.error(
                    "client.filter.field_denied_or_unknown",
                    format!(
                        "filter field `{name}` is absent from selected model `{}`",
                        model.id
                    ),
                )
            })?;
        let relationship = model.relationship(name).ok_or_else(|| {
            ClientCompileError::manifest(
                "client.manifest.filter_relationship",
                format!(
                    "filter plan for model `{}` references absent relationship `{name}`",
                    model.id
                ),
            )
        })?;
        let target = self
            .manifest
            .models
            .get(&relationship.target_model)
            .ok_or_else(|| {
                ClientCompileError::manifest(
                    "client.manifest.filter_relationship",
                    format!(
                        "filter relationship `{}.{name}` has an absent target",
                        model.id
                    ),
                )
            })?;
        if input.target_type != target.filter_input.type_name {
            return Err(ClientCompileError::manifest(
                "client.manifest.filter_relationship",
                format!(
                    "filter relationship `{}.{name}` targets input `{}` but model `{}` declares `{}`",
                    model.id,
                    input.target_type,
                    target.id,
                    target.filter_input.type_name
                ),
            ));
        }
        Ok(target)
    }

    fn boolean_list(
        &self,
        operator: &str,
        value: Argument<'_>,
        model: &ClientModel,
        depth: u64,
        constraints: &mut BTreeMap<String, VariableUseConstraint>,
    ) -> Result<(), ClientCompileError> {
        let input_type = &model.filter_input.type_name;
        let limit = self.manifest.execution.max_bool_width;
        match value {
            Argument::Literal(JsonValue::Null) => return Ok(()),
            Argument::Variable(name) => {
                self.variable(name, &format!("[{input_type}!]"))?;
                constrain_variable(
                    constraints,
                    name,
                    VariableUseConstraint::list(limit, Some(VariableUseConstraint::filter(depth))),
                );
                return Ok(());
            }
            _ => {}
        }
        let (len, items) = value.items().ok_or_else(|| {
            self.error(
                "client.filter.boolean_list",
                format!("filter operator `{operator}` must contain a list of objects"),
            )
        })?;
        self.width(operator, len, limit)?;
        for item in items {
            if let Argument::Variable(name) = item {
                self.variable(name, &format!("{input_type}!"))?;
                constrain_variable(constraints, name, VariableUseConstraint::filter(depth));
            } else {
                self.filter(item, model, input_type, depth, constraints)?;
            }
        }
        Ok(())
    }

    fn width(&self, operator: &str, actual: usize, maximum: u64) -> Result<(), ClientCompileError> {
        let actual = u64::try_from(actual).unwrap_or(u64::MAX);
        if actual <= maximum {
            return Ok(());
        }
        Err(self.error(
            "client.filter.width_limit",
            format!(
                "filter operator `{operator}` contains {actual} items, exceeding its limit {maximum}"
            ),
        ))
    }

    fn comparison(
        &self,
        source: Argument<'_>,
        model: &ClientModel,
        semantics: &ClientFilterField,
        mixed_filter: bool,
        constraints: &mut BTreeMap<String, VariableUseConstraint>,
    ) -> Result<(), ClientCompileError> {
        let field_name = &semantics.name;
        let field = model.field(field_name).ok_or_else(|| {
            ClientCompileError::manifest(
                "client.manifest.filter_field",
                format!(
                    "filter plan for model `{}` references absent field `{field_name}`",
                    model.id
                ),
            )
        })?;
        let operators = source.fields().ok_or_else(|| {
            self.error(
                "client.filter.comparison_object",
                format!(
                    "filter field `{}.{field_name}` must contain a comparison object",
                    model.id
                ),
            )
        })?;
        for (operator, operand) in operators {
            if !semantics.operators.contains(operator) {
                return Err(self.error(
                    "client.filter.operator_denied_or_unknown",
                    format!(
                        "filter operator `{operator}` is absent from selected field `{}.{field_name}`",
                        model.id
                    ),
                ));
            }
            match (operator.as_str(), operand) {
                ("_in" | "_nin", Argument::Variable(name)) => {
                    self.variable(name, &format!("[{}!]", field.scalar))?;
                    constrain_variable(
                        constraints,
                        name,
                        VariableUseConstraint::list(self.manifest.execution.max_in_list, None),
                    );
                }
                ("_in" | "_nin", _) => {
                    let (len, items) = operand.items().ok_or_else(|| {
                        self.error(
                            "client.filter.list_required",
                            format!("filter operator `{operator}` requires a list"),
                        )
                    })?;
                    self.width(operator, len, self.manifest.execution.max_in_list)?;
                    for item in items {
                        self.operand(item, model, field, &field.scalar, &field.codec, false)?;
                    }
                }
                ("_is_null", Argument::Variable(name)) => self.variable(name, "Boolean")?,
                ("_is_null", Argument::Literal(JsonValue::Bool(_) | JsonValue::Null)) => {}
                ("_is_null", _) => {
                    return Err(self.error(
                        "client.filter.boolean_required",
                        "filter operator `_is_null` requires a boolean or null",
                    ));
                }
                // v5 checks literal _has_key against the JSON field codec in a
                // folded filter, but requires a string in a mixed filter.
                ("_has_key", _) if mixed_filter => {
                    self.operand(operand, model, field, "String", "string", true)?
                }
                _ => self.operand(operand, model, field, &field.scalar, &field.codec, true)?,
            }
        }
        Ok(())
    }

    fn operand(
        &self,
        source: Argument<'_>,
        model: &ClientModel,
        field: &ClientField,
        scalar: &str,
        codec: &str,
        nullable: bool,
    ) -> Result<(), ClientCompileError> {
        let value = match source {
            Argument::Variable(name) if nullable => return self.variable(name, scalar),
            Argument::Variable(name) => return self.variable(name, &format!("{scalar}!")),
            Argument::Literal(value) => value,
            Argument::List(_) | Argument::Object(_) => {
                return Err(self.error(
                    "client.filter.operand",
                    format!(
                        "filter operand on `{}.{}` cannot contain a nested variable",
                        model.id, field.name
                    ),
                ));
            }
        };
        if scalar_json_literal_matches(value, scalar, codec, nullable) {
            return Ok(());
        }
        Err(self.error(
            "client.filter.literal_type",
            format!(
                "filter literal for `{}.{}` does not match scalar `{}` / codec `{}`{}",
                model.id,
                field.name,
                scalar,
                codec,
                if nullable { " or null" } else { "" }
            ),
        ))
    }

    pub(super) fn validate_order(
        &self,
        semantics: &ClientOrderSemantics,
    ) -> Result<(), ClientCompileError> {
        let source = Argument::from(self.source);
        match source {
            Argument::Literal(JsonValue::Null) => return Ok(()),
            Argument::Variable(name) => return self.variable(name, &self.argument.graphql_type()),
            _ => {}
        }
        let (_, entries) = source.items().ok_or_else(|| {
            self.error(
                "client.order.list_required",
                "order_by must be a list or null",
            )
        })?;
        for entry in entries {
            if let Argument::Variable(name) = entry {
                self.variable(name, &format!("{}!", self.argument.type_name))?;
                continue;
            }
            let mut fields = entry.fields().ok_or_else(|| {
                self.error(
                    "client.order.object_required",
                    "each order_by entry must be an object",
                )
            })?;
            let (Some((field, direction)), None) = (fields.next(), fields.next()) else {
                return Err(self.error(
                    "client.order.ambiguous",
                    "each order_by entry must contain exactly one field to declare priority",
                ));
            };
            if !semantics.fields.contains(field) {
                return Err(self.error(
                    "client.order.field_denied_or_unknown",
                    format!("order_by field `{field}` is absent from the selected model"),
                ));
            }
            match direction {
                Argument::Variable(name) => self.variable(name, "order_by")?,
                Argument::Literal(JsonValue::String(value)) => {
                    if !semantics.values.contains(value) {
                        return Err(self.error(
                            "client.order.direction",
                            format!(
                                "order_by direction `{value}` is absent from the selected manifest"
                            ),
                        ));
                    }
                }
                _ => {
                    return Err(self.error(
                        "client.order.direction",
                        format!("order_by field `{field}` must use a declared direction enum"),
                    ))
                }
            }
        }
        Ok(())
    }
}

fn constrain_variable(
    constraints: &mut BTreeMap<String, VariableUseConstraint>,
    name: &str,
    constraint: VariableUseConstraint,
) {
    constraints
        .entry(name.to_string())
        .and_modify(|existing| existing.intersect(&constraint))
        .or_insert(constraint);
}

pub(super) fn scalar_json_literal_matches(
    value: &JsonValue,
    scalar: &str,
    codec: &str,
    nullable: bool,
) -> bool {
    match (scalar, codec, value) {
        (_, _, JsonValue::Null) => nullable,
        ("ID" | "String", "string", JsonValue::String(_))
        | ("Timestamptz", "string_unvalidated_timestamp", JsonValue::String(_))
        | ("Boolean", "boolean", JsonValue::Bool(_)) => true,
        ("Bytea", "base64", JsonValue::String(value)) => canonical_standard_base64(value).is_some(),
        ("Int", "int32", JsonValue::Number(number)) => {
            number
                .as_i64()
                .is_some_and(|number| i32::try_from(number).is_ok())
                || number
                    .as_u64()
                    .is_some_and(|number| i32::try_from(number).is_ok())
        }
        ("Float", "float64", JsonValue::Number(number)) => {
            number.as_f64().is_some_and(f64::is_finite)
        }
        ("BigInt", "json_number_precision_limited", JsonValue::Number(number)) => {
            json_number_is_safe_integer(number)
        }
        ("JSON", "json", value) => json_value_roundtrips_javascript(value),
        _ => false,
    }
}

pub(super) fn json_value_roundtrips_javascript(value: &JsonValue) -> bool {
    match value {
        JsonValue::Number(number) => json_number_roundtrips_javascript(number),
        JsonValue::Array(values) => values.iter().all(json_value_roundtrips_javascript),
        JsonValue::Object(values) => values.values().all(json_value_roundtrips_javascript),
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::String(_) => true,
    }
}

pub(super) fn json_number_roundtrips_javascript(number: &serde_json::Number) -> bool {
    let Some(value) = number.as_f64().filter(|value| value.is_finite()) else {
        return false;
    };
    value.fract() != 0.0 || value.abs() <= 9_007_199_254_740_991.0
}

pub(super) fn json_number_is_safe_integer(number: &serde_json::Number) -> bool {
    const JS_MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
    json_number_is_negative_zero(number)
        || number
            .as_i64()
            .is_some_and(|number| number.unsigned_abs() <= JS_MAX_SAFE_INTEGER)
        || number
            .as_u64()
            .is_some_and(|number| number <= JS_MAX_SAFE_INTEGER)
}

pub(super) fn json_number_is_negative_zero(number: &serde_json::Number) -> bool {
    number
        .as_f64()
        .is_some_and(|number| number == 0.0 && number.is_sign_negative())
}

pub(super) fn canonical_standard_base64(value: &str) -> Option<String> {
    base64::engine::general_purpose::STANDARD
        .decode(value.as_bytes())
        .ok()
        .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(members: Vec<CompiledMember>) -> CompiledObject {
        CompiledObject {
            typename: "todo".into(),
            storage: CompiledStorage::Embedded,
            members,
        }
    }

    fn branch(
        semantic: CompiledBranchSemantic,
        cardinality: Cardinality,
        limit: Option<u64>,
        selection: CompiledObject,
    ) -> CompiledMember {
        let mut arguments = BTreeMap::new();
        if let Some(limit) = limit {
            arguments.insert(
                "limit".to_owned(),
                CompiledArgument::Literal {
                    value: JsonValue::from(limit),
                    wire: limit.to_string(),
                },
            );
        }
        CompiledMember::Branch(Box::new(CompiledBranch {
            semantic,
            response_key: "items".into(),
            field: "items".into(),
            cardinality,
            nullable: false,
            arguments,
            dependencies: Vec::new(),
            coverage: Some(CompiledCoverage {
                kind: "offset".into(),
                offset_argument: None,
                limit_argument: Some("limit".into()),
                default_limit: Some(100),
                max_limit: Some(1000),
            }),
            filter: None,
            order: None,
            pagination: None,
            relationship: None,
            selection,
        }))
    }

    /// The compiler's arithmetic is the service's: nested lists multiply,
    /// one-to-one relationships add one row, aggregates count their nodes.
    #[test]
    fn row_cost_matches_the_service() {
        let many = |limit, selection| {
            branch(
                CompiledBranchSemantic::Relationship,
                Cardinality::Many,
                limit,
                selection,
            )
        };
        // orders(limit: 1000) { items(limit: 1000) { id } }
        let nested = object(vec![many(Some(1000), object(Vec::new()))]);
        assert_eq!(compiled_object_rows(&nested, 1), 1000);
        assert_eq!(
            row_cost::page(1000, compiled_object_rows(&nested, 1)),
            1_001_000
        );
        // An absent limit is the default page.
        assert_eq!(
            compiled_object_rows(&object(vec![many(None, object(Vec::new()))]), 1),
            100
        );
        // A belongs-to costs one row plus what it carries.
        let one = branch(
            CompiledBranchSemantic::Relationship,
            Cardinality::One,
            None,
            object(Vec::new()),
        );
        assert_eq!(compiled_object_rows(&object(vec![one]), 1), 1);
        // items_aggregate(limit: 7) { aggregate { count } nodes { id } }
        let aggregate = branch(
            CompiledBranchSemantic::Aggregate,
            Cardinality::One,
            Some(7),
            object(vec![
                branch(
                    CompiledBranchSemantic::AggregateFields,
                    Cardinality::One,
                    None,
                    object(Vec::new()),
                ),
                branch(
                    CompiledBranchSemantic::AggregateNodes,
                    Cardinality::Many,
                    None,
                    object(Vec::new()),
                ),
            ]),
        );
        assert_eq!(compiled_object_rows(&object(vec![aggregate]), 1), 7);
    }
}

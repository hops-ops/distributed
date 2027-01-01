use super::*;

#[cfg(all(test, any(feature = "sqlite", feature = "postgres")))]
mod client_surface_parity_tests {
    use std::any::TypeId;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use super::*;
    use crate::command::CommandConsistency;
    use crate::command::TypedCommandContract;
    use crate::command::{CommandInputType, CommandOutputType, CommandTypeDef, CommandTypeField};
    use crate::graphql::commands::TypedCommandInventory;
    #[cfg(feature = "sqlite")]
    use crate::graphql::ModelNormalization;
    use crate::graphql::{
        claim, col, ClientRootOperation, DistributedClientSurfaceExport, ReadPermission,
    };
    use crate::table::{ColumnType, PrimaryKey, TableColumn, TableKind, TableSchema};
    #[cfg(feature = "sqlite")]
    use crate::table::{RelationshipDef, RelationshipKind};

    fn orders() -> TableSchema {
        TableSchema {
            model_name: "OrderView".into(),
            table_name: "orders".into(),
            columns: vec![
                TableColumn {
                    primary_key: true,
                    ..TableColumn::new("order_id", "order_id", ColumnType::Text)
                },
                TableColumn::new("status", "status", ColumnType::Text),
                TableColumn {
                    ..TableColumn::new("metadata", "metadata", ColumnType::Json)
                },
            ],
            primary_key: PrimaryKey::new(["order_id"]),
            version_column: Some("_sourced_version".into()),
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        }
    }

    fn duplicated_introspection_fragment_dag(depth: usize) -> String {
        let mut document = String::from("query Introspection { ...F0 }\n");
        for index in 0..depth {
            document.push_str(&format!(
                "fragment F{index} on Query {{ ...F{} ...F{} }}\n",
                index + 1,
                index + 1
            ));
        }
        document.push_str(&format!("fragment F{depth} on Query {{ __typename }}\n"));
        document
    }

    fn test_command<I, O>(
        command_name: &str,
        field_name: &str,
        roles: &[&str],
    ) -> TypedCommandContract
    where
        I: CommandInputType + 'static,
        O: CommandOutputType + 'static,
    {
        TypedCommandContract {
            name: command_name.into(),
            field_name: field_name.into(),
            roles: roles.iter().map(|role| (*role).into()).collect(),
            input: I::command_type().with_type_id(TypeId::of::<I>()),
            output: O::command_type().with_type_id(TypeId::of::<O>()),
            input_type_id: TypeId::of::<I>(),
            output_type_id: TypeId::of::<O>(),
            consistency: CommandConsistency::Succeeded,
            input_defaults: Vec::new(),
            projected_model: None,
            direct_projection: None,
            projections: Default::default(),
        }
    }

    fn test_service_binding(
        service_id: &str,
        commands: &TypedCommandInventory,
    ) -> TypedServiceCommandBinding {
        TypedServiceCommandBinding::from_contracts(service_id, &commands.contracts_for_binding())
            .unwrap()
    }

    fn type_field_names(sdl: &str, type_name: &str) -> BTreeSet<String> {
        definition_field_names(sdl, "type", type_name)
    }

    fn input_field_names(sdl: &str, type_name: &str) -> BTreeSet<String> {
        definition_field_names(sdl, "input", type_name)
    }

    fn definition_field_names(sdl: &str, declaration: &str, type_name: &str) -> BTreeSet<String> {
        let marker = format!("{declaration} {type_name} {{");
        let body = sdl
            .split_once(&marker)
            .unwrap_or_else(|| panic!("missing `{marker}` in SDL:\n{sdl}"))
            .1
            .split_once('}')
            .expect("type block should close")
            .0;
        body.lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                line.split(['(', ':'])
                    .next()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            })
            .collect()
    }

    #[cfg(feature = "sqlite")]
    fn protocol_engine(namespace: &str) -> GraphqlEngine {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .protocol_token_key([7; 32])
            .protocol_namespace(namespace)
            .build()
            .unwrap()
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn protocol_surface_export_cache_is_engine_scoped_and_shared_by_engine_clones() {
        let engine = Arc::new(protocol_engine("first-engine"));
        let cloned = engine.clone();
        let another = protocol_engine("second-engine");
        let export = &engine.inner.protocol.as_ref().unwrap().roles["user"]
            .surface
            .export;
        let cloned_export = &cloned.inner.protocol.as_ref().unwrap().roles["user"]
            .surface
            .export;
        let other_export = &another.inner.protocol.as_ref().unwrap().roles["user"]
            .surface
            .export;
        assert!(std::ptr::eq(
            export.manifest_ref().unwrap(),
            cloned_export.manifest_ref().unwrap()
        ));
        assert!(!std::ptr::eq(
            export.manifest_ref().unwrap(),
            other_export.manifest_ref().unwrap()
        ));
        let fresh = engine
            .client_surface_for_role("user")
            .unwrap()
            .manifest()
            .unwrap();
        assert_eq!(export.manifest_ref().unwrap(), &fresh);
        assert_eq!(other_export.manifest_ref().unwrap(), &fresh);
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn repeated_protocol_accumulators_reuse_metadata_but_release_request_authority() {
        use crate::command_dispatch::VerifiedPrincipal;
        let engine = protocol_engine("request-cache-test");
        let export = &engine.inner.protocol.as_ref().unwrap().roles["user"]
            .surface
            .export;
        let owners = export.manifest_cache_owners();
        let mut session = Session::new();
        session.set("x-roles", "user");
        let request = Request::new("{ __typename }").data(VerifiedPrincipal::test_oidc(
            "https://issuer.example",
            "principal-a",
            &["orders-service"],
        ));
        let authority = resolve_execution_authority(&engine.inner, &session, &request).unwrap();
        let first = engine
            .protocol_accumulator(&authority, &session, &request)
            .unwrap_or_else(|_| panic!("first request authority"))
            .unwrap();
        assert_eq!(export.manifest_cache_owners(), owners + 1);
        let second = engine
            .protocol_accumulator(&authority, &session, &request)
            .unwrap_or_else(|_| panic!("second request authority"))
            .unwrap();
        assert_eq!(export.manifest_cache_owners(), owners + 2);
        drop(first);
        drop(second);
        assert_eq!(export.manifest_cache_owners(), owners);
    }

    #[cfg(feature = "sqlite")]
    fn policy_protocol_engine(namespace: &str, claim_key: &str) -> GraphqlEngine {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        policy_protocol_engine_on(pool, namespace, claim_key, true)
    }

    #[cfg(feature = "sqlite")]
    fn policy_protocol_engine_on(
        pool: sqlx::SqlitePool,
        namespace: &str,
        claim_key: &str,
        policy_column_granted: bool,
    ) -> GraphqlEngine {
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user");
        let grant = builder
            .permissions
            .get_mut("user")
            .and_then(|grants| grants.get_mut("OrderView"))
            .unwrap();
        grant.row_filter = Some(col("status").eq(claim(claim_key)));
        if !policy_column_granted {
            grant.all_columns = false;
            grant.columns = Some(BTreeSet::from(["order_id".to_string()]));
        }
        builder
            .protocol_token_key([7; 32])
            .protocol_namespace(namespace)
            .build()
            .unwrap()
    }

    #[cfg(feature = "sqlite")]
    fn preset_protocol_engine() -> GraphqlEngine {
        let mut engine = protocol_engine("preset-test");
        Arc::get_mut(&mut engine.inner)
            .expect("test owns the only engine Arc")
            .protocol
            .as_mut()
            .expect("protocol")
            .roles
            .get_mut("user")
            .expect("user protocol surface")
            .surface
            .trusted_presets = vec![
            ClientTrustedPresetDescriptor {
                name: "x-default-status".into(),
                codec: "string".into(),
            },
            ClientTrustedPresetDescriptor {
                name: "x-order-id".into(),
                codec: "string".into(),
            },
        ];
        engine
    }

    #[cfg(feature = "sqlite")]
    fn distributed_extension(response: &Response) -> serde_json::Value {
        serde_json::to_value(
            response
                .extensions
                .get("distributed")
                .expect("configured protocol response must carry one envelope"),
        )
        .unwrap()
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn client_manifest_exports_the_exact_runtime_execution_limits() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .max_depth(6)
            .max_fields(37)
            .max_rows(4_321)
            .max_in_list(9)
            .max_bool_width(3)
            .build()
            .unwrap();

        let manifest = engine.client_manifest_for_role("user").unwrap();
        assert_eq!(
            manifest.execution,
            crate::graphql::ClientExecutionLimits {
                max_depth: 6,
                max_fields: 37,
                max_rows: 4_321,
                max_bool_width: 3,
                max_in_list: 9,
            }
        );
    }

    /// The `root_field` metric label is the schema field, never the client's
    /// alias, and anything the role's surface does not serve is `_`.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn metric_root_field_is_the_schema_field_not_the_alias() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .build()
            .unwrap();
        let surface = engine.inner.role_surfaces.get("user");
        let root = engine.inner.role_surfaces["user"].query_fields[0]
            .name
            .clone();
        let label = |document: &str| {
            super::request::metric_root_field(&mut Request::new(document), surface)
        };

        assert_eq!(label(&format!("{{ {root} {{ order_id }} }}")), root);
        assert_eq!(
            label(&format!("{{ anyClientText123: {root} {{ order_id }} }}")),
            root
        );
        assert_eq!(label("{ __typename }"), "_");
        assert_eq!(label("{ notAField }"), "_");
        assert_eq!(label("not graphql"), "_");
        assert_eq!(
            super::request::metric_root_field(
                &mut Request::new(format!("{{ {root} {{ order_id }} }}")),
                None
            ),
            "_"
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn graphiql_isolated_introspection_does_not_change_the_client_contract() {
        let build = |graphiql| {
            let pool = sqlx::sqlite::SqlitePoolOptions::new()
                .connect_lazy("sqlite::memory:")
                .unwrap();
            let project = ReadModelCatalog::new("orders-service").table_schema(orders());
            GraphqlEngine::from_schema_catalog(&project, pool)
                .unwrap()
                .identity(crate::graphql::IdentityConfig::dev_headers())
                .roles(&["user"])
                .grant_all("user")
                .client_application_surface("console", ["user"], ["user"])
                .protocol_token_key([7; 32])
                .graphiql(graphiql)
                .build()
                .unwrap()
        };
        let without_graphiql = build(false);
        let with_graphiql = build(true);
        let generated = without_graphiql
            .client_manifest_for_application("console", &["user"], &["user"])
            .unwrap();
        let runtime = with_graphiql
            .client_manifest_for_application("console", &["user"], &["user"])
            .unwrap();

        assert_eq!(generated, runtime);
        assert_eq!(runtime.execution.max_depth, 8);
        assert_eq!(runtime.execution.max_fields, 500);
        assert_eq!(runtime.execution.max_rows, 200_000);
        assert_eq!(
            with_graphiql.inner.schemas.get("user").unwrap().sdl(),
            with_graphiql
                .inner
                .graphiql_schemas
                .get("user")
                .unwrap()
                .sdl()
        );

        let mut session = Session::new();
        session.set("x-roles", "user");
        let deep_introspection = r#"
            query GraphiqlIntrospection {
              __type(name: "OrderView") {
                fields {
                  type {
                    ofType {
                      ofType {
                        ofType {
                          ofType {
                            ofType {
                              ofType {
                                ofType {
                                  name
                                }
                              }
                            }
                          }
                        }
                      }
                    }
                  }
                }
              }
            }
        "#;
        let strict = without_graphiql
            .execute(&session, Request::new(deep_introspection))
            .await;
        assert!(
            strict.is_err(),
            "the normal schema must retain the manifest-fingerprinted depth limit"
        );
        let relaxed = with_graphiql
            .execute(&session, Request::new(deep_introspection))
            .await;
        assert!(
            !relaxed.is_err(),
            "pure GraphiQL introspection should use its isolated allowance: {:?}",
            relaxed.errors
        );

        let mut dag_request = Request::new(duplicated_introspection_fragment_dag(32));
        assert!(
            !has_multiple_protocol_query_roots(&with_graphiql.inner, "user", &mut dag_request),
            "protocol root analysis must memoize shared fragment DAGs"
        );
        let executable_dag = duplicated_introspection_fragment_dag(12);
        let dag_response = with_graphiql
            .execute(&session, Request::new(&executable_dag))
            .await;
        assert!(
            !dag_response.is_err(),
            "memoized introspection DAG should execute: {:?}",
            dag_response.errors
        );
        let dag_stream = with_graphiql
            .execute_stream(&session, Request::new(executable_dag))
            .collect::<Vec<_>>()
            .await;
        assert_eq!(dag_stream.len(), 1);
        assert!(
            !dag_stream[0].is_err(),
            "memoized introspection DAG should execute through the streaming path"
        );

        let disabled = with_graphiql
            .execute(
                &session,
                Request::new("{ __schema { queryType { name } } }").disable_introspection(),
            )
            .await;
        assert_eq!(
            disabled.data,
            async_graphql::Value::Null,
            "GraphiQL must not override request-level introspection denial"
        );
        let streamed = with_graphiql
            .execute_stream(
                &session,
                Request::new("{ __schema { queryType { name } } }").disable_introspection(),
            )
            .collect::<Vec<_>>()
            .await;
        assert_eq!(streamed.len(), 1);
        assert_eq!(
            streamed[0].data,
            async_graphql::Value::Null,
            "the streaming path must preserve request-level introspection denial"
        );
    }

    #[test]
    fn graphiql_relaxation_is_selected_only_for_pure_introspection() {
        let classify = |mut request| is_pure_introspection_request(&mut request);
        assert!(classify(Request::new(
            "query Introspection { __schema { queryType { name } } }"
        )));
        assert!(classify(
            Request::new(
                "query App { orders { order_id } } query Introspection { __type(name: \"OrderView\") { name } }"
            )
            .operation_name("Introspection")
        ));
        assert!(classify(Request::new(
            "query ThroughFragment { ...Introspection } fragment Introspection on Query { __schema { queryType { name } } }"
        )));
        assert!(!classify(Request::new(
            "query Mixed { __typename orders { order_id } }"
        )));
        assert!(!classify(Request::new(
            "query App { orders { order_id } } query Introspection { __schema { queryType { name } } }"
        )));
        assert!(!classify(Request::new(
            "mutation NotIntrospection { __typename }"
        )));
        assert!(!classify(Request::new(
            "query ThroughFragment { ...Missing }"
        )));
        assert!(!classify(
            Request::new("{ __schema { queryType { name } } }").disable_introspection()
        ));

        let mut cached_application =
            Request::new("query Introspection { __schema { queryType { name } } }");
        cached_application.set_parsed_query(
            async_graphql::parser::parse_query("query App { orders { order_id } }").unwrap(),
        );
        assert!(
            !is_pure_introspection_request(&mut cached_application),
            "classification must inspect the same cached AST async-graphql executes"
        );

        assert!(
            classify(Request::new(duplicated_introspection_fragment_dag(32))),
            "shared fragment DAGs must be memoized rather than expanded exponentially"
        );

        let over_budget = (0..=REQUEST_ANALYSIS_MAX_SELECTIONS)
            .map(|index| format!("f{index}: __typename"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !classify(Request::new(format!("query TooWide {{ {over_budget} }}"))),
            "untrusted classifier work must remain explicitly bounded"
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn configured_protocol_attaches_stable_role_and_identity_bound_envelopes() {
        use crate::command_dispatch::VerifiedPrincipal;

        let engine = protocol_engine("public/graphql");
        let manifest = engine.client_manifest_for_role("user").unwrap();
        let role_info = &engine
            .inner
            .protocol
            .as_ref()
            .unwrap()
            .roles
            .get("user")
            .unwrap();
        assert_eq!(
            role_info.surface.schema_fingerprint,
            manifest.schema_fingerprint
        );
        assert_eq!(
            role_info.surface.protocol_fingerprint,
            manifest.protocol_fingerprint
        );

        let mut session = Session::new();
        session.set("x-roles", "user");
        session.set("x-tenant", "tenant-a");
        let principal = VerifiedPrincipal::test_oidc(
            "https://issuer.example",
            "principal-a",
            &["orders-service"],
        );
        let first = engine
            .execute(
                &session,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        let second = engine
            .execute(
                &session,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        let first = distributed_extension(&first);
        let second = distributed_extension(&second);
        assert_eq!(first, second);
        assert_eq!(first["protocolVersion"], 1);
        assert_eq!(first["schemaHash"], manifest.schema_fingerprint);
        assert_digest(first["operation"].as_str().unwrap());
        let scope = first["cacheScope"].as_str().unwrap();
        assert!(scope.starts_with("v1.cache-scope."));
        assert!(!scope.contains("principal-a"));
        assert!(!scope.contains("tenant-a"));

        let generated_role_request = |name: &str, schema_hash: &str| -> Request {
            serde_json::from_value(serde_json::json!({
                "query": "{ __typename }",
                "extensions": {
                    "distributed": {
                        "client": {
                            "surface": {"kind": "role", "name": name},
                            "schemaHash": schema_hash
                        }
                    }
                }
            }))
            .expect("generated role request")
        };
        let generated_response = engine
            .execute(
                &session,
                generated_role_request("user", &manifest.schema_fingerprint)
                    .data(principal.clone()),
            )
            .await;
        assert_eq!(first, distributed_extension(&generated_response));
        for invalid in [
            generated_role_request("admin", &manifest.schema_fingerprint),
            generated_role_request("user", "sha256:stale-generation"),
        ] {
            let response = engine.execute(&session, invalid).await;
            assert!(response.is_err());
            assert!(!response.extensions.contains_key("distributed"));
        }

        let mut other_session = session.clone();
        other_session.set("user-agent", "a totally different browser");
        let other_session_response = engine
            .execute(
                &other_session,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        assert_eq!(
            first["cacheScope"],
            distributed_extension(&other_session_response)["cacheScope"]
        );

        let mut other_user = session.clone();
        other_user.set("x-user-id", "user-b");
        let other_user_response = engine
            .execute(
                &other_user,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        assert_ne!(
            first["cacheScope"],
            distributed_extension(&other_user_response)["cacheScope"]
        );

        let other_principal = VerifiedPrincipal::test_oidc(
            "https://issuer.example",
            "principal-b",
            &["orders-service"],
        );
        let other_principal_response = engine
            .execute(
                &session,
                Request::new("{ __typename }").data(other_principal),
            )
            .await;
        assert_ne!(
            first["cacheScope"],
            distributed_extension(&other_principal_response)["cacheScope"]
        );

        let other_namespace = protocol_engine("internal/graphql");
        let namespaced_response = other_namespace
            .execute(&session, Request::new("{ __typename }").data(principal))
            .await;
        assert_ne!(
            first["cacheScope"],
            distributed_extension(&namespaced_response)["cacheScope"]
        );
    }

    /// A client that keeps rows (`js/src/offline`) stores them for the user
    /// the envelope names. That holds only while an answer never names one
    /// user under the scope of another.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn the_envelope_names_the_user_its_scope_was_issued_to() {
        let engine = protocol_engine("envelope-user");
        let mut scopes = std::collections::BTreeMap::new();
        for user in [None, Some("ada"), Some("bob"), Some("ada"), Some("")] {
            let mut session = Session::new();
            session.set("x-roles", "user");
            if let Some(user) = user {
                session.set("x-user-id", user);
            }
            let response = engine
                .execute(&session, Request::new("{ __typename }"))
                .await;
            let envelope = distributed_extension(&response);
            let named = user.filter(|user| !user.is_empty());
            assert_eq!(envelope.get("user"), named.map(Into::into).as_ref());
            let scope = envelope["cacheScope"].as_str().unwrap().to_string();
            assert!(!scope.contains("ada"));
            assert_eq!(
                scopes.entry(scope).or_insert(user),
                &user,
                "one scope names one user"
            );
        }
        assert_eq!(scopes.len(), 4, "every user has a scope of their own");
    }

    /// What a client learns when the role that opened its surface is taken
    /// away, and that a new schema does not read the same.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn only_a_missing_role_is_refused_as_forbidden() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["admin", "user"])
            .grant_all("admin")
            .grant_all("user")
            .client_application_surface("shop", ["user"], ["user"])
            .protocol_token_key([7; 32])
            .build()
            .unwrap();
        let role = serde_json::json!({"kind": "role", "name": "user"});
        let application = serde_json::json!({
            "kind": "application", "name": "shop", "eligible_roles": ["user"], "schema_roles": ["user"]
        });
        let hash = |surface: &serde_json::Value| {
            let protocol = engine.inner.protocol.as_ref().unwrap();
            if surface == &role {
                protocol.roles["user"].surface.schema_fingerprint.clone()
            } else {
                protocol.applications["shop"]
                    .surface
                    .schema_fingerprint
                    .clone()
            }
        };
        let answer = |roles: &'static str, client: Option<(serde_json::Value, String)>| {
            let mut session = Session::new();
            session.set("x-user-id", "ada");
            session.set("x-roles", roles);
            let request: Request = serde_json::from_value(match client {
                None => serde_json::json!({"query": "{ __typename }"}),
                Some((surface, schema_hash)) => serde_json::json!({
                    "query": "{ __typename }",
                    "extensions": {"distributed": {"client": {
                        "surface": surface, "schemaHash": schema_hash
                    }}}
                }),
            })
            .unwrap();
            let engine = &engine;
            async move { serde_json::to_value(engine.execute(&session, request).await).unwrap() }
        };
        let stale = || "sha256:stale".to_string();

        for surface in [&role, &application] {
            let served = answer("user", Some((surface.clone(), hash(surface)))).await;
            assert!(served.get("errors").is_none(), "{served}");

            for schema_hash in [hash(surface), stale()] {
                let refused = answer("admin", Some((surface.clone(), schema_hash))).await;
                assert_eq!(refused["errors"][0]["extensions"]["code"], "FORBIDDEN");
                assert!(refused.get("extensions").is_none(), "{refused}");
            }

            let outdated = answer("user", Some((surface.clone(), stale()))).await;
            assert!(
                outdated["errors"][0].get("extensions").is_none(),
                "{outdated}"
            );
        }
        let unknown = answer("ghost", None).await;
        assert_eq!(unknown["errors"][0]["extensions"]["code"], "FORBIDDEN");
        let unnamed = answer("admin,user", None).await;
        assert!(
            unnamed["errors"][0].get("extensions").is_none(),
            "{unnamed}"
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn multi_role_without_named_surface_is_rejected() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["admin", "user"])
            .grant_all("admin")
            .grant_all("user")
            .protocol_token_key([7; 32])
            .build()
            .unwrap();
        let mut dual = Session::new();
        dual.set("x-roles", "admin,user");
        dual.set("x-user-id", "person-1");
        let response = engine.execute(&dual, Request::new("{ __typename }")).await;
        assert!(
            response.is_err(),
            "multi-role must name a surface: {response:?}"
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn anonymous_application_surface_opens_without_asserted_roles() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["anonymous", "user"])
            .grant_all("anonymous")
            .grant_all("user")
            .client_application_surface("public", ["anonymous"], ["anonymous"])
            .protocol_token_key([7; 32])
            .build()
            .unwrap();
        let manifest = engine
            .client_manifest_for_application("public", &["anonymous"], &["anonymous"])
            .unwrap();
        let request: Request = serde_json::from_value(serde_json::json!({
            "query": "{ __typename }",
            "extensions": {
                "distributed": {
                    "client": {
                        "surface": {
                            "kind": "application",
                            "name": "public",
                            "eligible_roles": ["anonymous"],
                            "schema_roles": ["anonymous"]
                        },
                        "schemaHash": manifest.schema_fingerprint
                    }
                }
            }
        }))
        .unwrap();
        let session = Session::new();
        let response = engine.execute(&session, request).await;
        assert!(
            !response.is_err(),
            "anonymous surface must open with empty identity: {:?}",
            response.errors
        );
        assert_eq!(
            distributed_extension(&response)["schemaHash"],
            manifest.schema_fingerprint
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn multi_role_principal_opens_portable_schema_subset_application_surface() {
        // eligible {admin,user} + schema privilege {user}: admin asserted alone
        // may open; execution uses privilege pack user (not admin grants).
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["admin", "user"])
            .grant_all("admin")
            .grant_all("user");
        // Restricted user policy; unrestricted admin. Schema privilege stays
        // user-only so the application contract keeps a portable claim preset.
        builder
            .permissions
            .get_mut("user")
            .and_then(|grants| grants.get_mut("OrderView"))
            .unwrap()
            .row_filter = Some(col("status").eq(claim("x-user-id")));
        let engine = builder
            .client_application_surface("console", ["admin", "user"], ["user"])
            .protocol_token_key([7; 32])
            .build()
            .unwrap();

        let manifest = engine
            .client_manifest_for_application("console", &["admin", "user"], &["user"])
            .expect("registered multi-role application manifest");
        assert_eq!(
            manifest.surface,
            crate::graphql::ClientSurfaceIdentity::application(
                "console",
                ["admin", "user"],
                ["user"],
            )
        );
        // Wire roles are eligible; schema privilege is user-only so x-user-id
        // remains a trusted preset (portable owner-style policy).
        let application_presets = &engine.inner.protocol.as_ref().unwrap().applications["console"]
            .surface
            .trusted_presets;
        assert_eq!(
            application_presets,
            &vec![ClientTrustedPresetDescriptor {
                name: "x-user-id".into(),
                codec: "string".into(),
            }]
        );
        // Intersecting admin∩user would drop the portable claim (admin has no
        // row filter). Confirm the user-only role surface still has the claim.
        assert_eq!(
            engine.inner.protocol.as_ref().unwrap().roles["user"]
                .surface
                .trusted_presets,
            vec![ClientTrustedPresetDescriptor {
                name: "x-user-id".into(),
                codec: "string".into(),
            }]
        );

        let request = |schema_hash: &str| -> Request {
            serde_json::from_value(serde_json::json!({
                "query": "{ __typename }",
                "extensions": {
                    "distributed": {
                        "client": {
                            "surface": {
                                "kind": "application",
                                "name": "console",
                                "eligible_roles": ["admin", "user"],
                                "schema_roles": ["user"]
                            },
                            "schemaHash": schema_hash
                        }
                    }
                }
            }))
            .expect("application protocol request")
        };

        // Admin alone is eligible — singleton set is enough when admin is
        // on the surface eligible list.
        let mut admin = Session::new();
        admin.set("x-roles", "admin");
        admin.set("x-user-id", "person-1");
        let admin_response = engine
            .execute(&admin, request(&manifest.schema_fingerprint))
            .await;
        let admin_envelope = distributed_extension(&admin_response);
        assert_eq!(admin_envelope["schemaHash"], manifest.schema_fingerprint);
        assert_eq!(
            admin_envelope["trustedPresets"],
            serde_json::json!([{"name": "x-user-id", "codec": "string", "value": "person-1"}])
        );

        let mut user = Session::new();
        user.set("x-roles", "user");
        user.set("x-user-id", "person-1");
        let user_response = engine
            .execute(&user, request(&manifest.schema_fingerprint))
            .await;
        let user_envelope = distributed_extension(&user_response);
        assert_eq!(user_envelope["schemaHash"], manifest.schema_fingerprint);
        assert_ne!(
            user_envelope["cacheScope"], admin_envelope["cacheScope"],
            "same surface privilege still scopes cache by asserted role set"
        );
        // Privilege pack is user for both openers (not admin unrestricted).
        assert_eq!(
            engine.inner.protocol.as_ref().unwrap().applications["console"].privilege_key,
            "user"
        );

        // user-only eligible surface: admin alone is denied; dual asserted
        // roles (x-roles includes user) may open.
        let pool2 = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project2 = ReadModelCatalog::new("orders-service").table_schema(orders());
        let user_only = GraphqlEngine::from_schema_catalog(&project2, pool2)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["admin", "user"])
            .grant_all("admin")
            .grant_all("user")
            .client_application_surface("console", ["user"], ["user"])
            .protocol_token_key([7; 32])
            .build()
            .unwrap();
        let user_only_manifest = user_only
            .client_manifest_for_application("console", &["user"], &["user"])
            .unwrap();
        let user_only_request = || -> Request {
            serde_json::from_value(serde_json::json!({
                "query": "{ __typename }",
                "extensions": {
                    "distributed": {
                        "client": {
                            "surface": {
                                "kind": "application",
                                "name": "console",
                                "eligible_roles": ["user"],
                                "schema_roles": ["user"]
                            },
                            "schemaHash": user_only_manifest.schema_fingerprint
                        }
                    }
                }
            }))
            .unwrap()
        };
        let denied = user_only.execute(&admin, user_only_request()).await;
        assert!(denied.is_err());
        assert!(!denied.extensions.contains_key("distributed"));
        let mut dual = admin.clone();
        dual.set("x-roles", "admin,user");
        let allowed = user_only.execute(&dual, user_only_request()).await;
        assert_eq!(
            distributed_extension(&allowed)["schemaHash"],
            user_only_manifest.schema_fingerprint
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn named_application_protocol_selection_is_registered_exact_and_role_bound() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["admin", "user"])
            .grant_all("admin")
            .grant_all("user")
            .client_application_surface("console", ["admin", "user"], ["admin", "user"])
            .protocol_token_key([7; 32])
            .build()
            .unwrap();
        let manifest = engine
            .client_manifest_for_application("console", &["user", "admin"], &["user", "admin"])
            .expect("registered application manifest");
        assert!(engine
            .client_manifest_for_application("console", &["user"], &["user"])
            .is_err());

        let request = |schema_hash: &str, roles: serde_json::Value| -> Request {
            serde_json::from_value(serde_json::json!({
                "query": "{ __typename }",
                "extensions": {
                    "distributed": {
                        "client": {
                            "surface": {
                                "kind": "application",
                                "name": "console",
                                "eligible_roles": roles,
                                "schema_roles": roles
                            },
                            "schemaHash": schema_hash
                        }
                    }
                }
            }))
            .expect("generated application request")
        };

        let mut user = Session::new();
        user.set("x-roles", "user");
        user.set("x-user-id", "person-1");
        let user_response = engine
            .execute(
                &user,
                request(
                    &manifest.schema_fingerprint,
                    serde_json::json!(["admin", "user"]),
                ),
            )
            .await;
        let user_envelope = distributed_extension(&user_response);
        assert_eq!(user_envelope["schemaHash"], manifest.schema_fingerprint);

        let mut admin = user.clone();
        admin.set("x-roles", "admin");
        let admin_response = engine
            .execute(
                &admin,
                request(
                    &manifest.schema_fingerprint,
                    serde_json::json!(["admin", "user"]),
                ),
            )
            .await;
        let admin_envelope = distributed_extension(&admin_response);
        assert_eq!(admin_envelope["schemaHash"], manifest.schema_fingerprint);
        assert_ne!(
            user_envelope["cacheScope"], admin_envelope["cacheScope"],
            "one application schema never erases the concrete authorized role"
        );

        for invalid in [
            request(
                &manifest.schema_fingerprint,
                serde_json::json!(["user", "admin"]),
            ),
            request(
                "sha256:stale-generation",
                serde_json::json!(["admin", "user"]),
            ),
        ] {
            let response = engine.execute(&user, invalid).await;
            assert!(response.is_err());
            assert!(!response.extensions.contains_key("distributed"));
        }
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn trusted_presets_are_session_derived_typed_and_scope_bound() {
        let engine = preset_protocol_engine();
        assert_eq!(
            engine.inner.protocol.as_ref().unwrap().roles["user"]
                .surface
                .trusted_presets,
            vec![
                ClientTrustedPresetDescriptor {
                    name: "x-default-status".into(),
                    codec: "string".into(),
                },
                ClientTrustedPresetDescriptor {
                    name: "x-order-id".into(),
                    codec: "string".into(),
                },
            ]
        );

        let mut session = Session::new();
        session.set("x-roles", "user");
        session.set("x-user-id", "person-1");
        session.set("x-order-id", "order-1");
        session.set("x-default-status", "assigned");
        let first = engine
            .execute(&session, Request::new("{ __typename }"))
            .await;
        let first = distributed_extension(&first);
        assert_eq!(
            first["trustedPresets"],
            serde_json::json!([
                {"name": "x-default-status", "codec": "string", "value": "assigned"},
                {"name": "x-order-id", "codec": "string", "value": "order-1"}
            ])
        );

        let mut changed = session.clone();
        changed.set("x-default-status", "queued");
        let changed = engine
            .execute(&changed, Request::new("{ __typename }"))
            .await;
        let changed = distributed_extension(&changed);
        assert_ne!(first["cacheScope"], changed["cacheScope"]);
        assert_eq!(changed["trustedPresets"][0]["value"], "queued");

        let mut missing = Session::new();
        missing.set("x-roles", "user");
        missing.set("x-user-id", "person-1");
        missing.set("x-order-id", "order-1");
        let response = engine
            .execute(&missing, Request::new("{ __typename }"))
            .await;
        assert!(response.is_err());
        assert!(!response.extensions.contains_key("distributed"));
    }

    #[test]
    fn unsigned_presets_from_session_enforce_canonical_safe_ranges() {
        for (codec, maximum) in [
            ("uint8", 255_u64),
            ("uint16", 65_535),
            ("uint32", 4_294_967_295),
            ("uint64_safe_integer", 9_007_199_254_740_991),
        ] {
            let descriptor = ClientTrustedPresetDescriptor {
                name: "x-revision".into(),
                codec: codec.into(),
            };
            let mut session = Session::new();
            for raw in ["0".to_string(), maximum.to_string()] {
                session.set("x-revision", &raw);
                assert_eq!(
                    crate::graphql::engine::protocol::resolve_protocol_preset(
                        &session,
                        &descriptor
                    )
                    .unwrap()
                    .value,
                    serde_json::json!(raw.parse::<u64>().unwrap())
                );
            }
            for raw in [
                "-1".to_string(),
                "-0".into(),
                "1.5".into(),
                "1.0".into(),
                "+1".into(),
                "01".into(),
                "NaN".into(),
                (maximum + 1).to_string(),
            ] {
                session.set("x-revision", &raw);
                assert!(crate::graphql::engine::protocol::resolve_protocol_preset(
                    &session,
                    &descriptor
                )
                .is_none());
            }
        }
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn row_policy_presets_follow_sql_claim_case_normalization() {
        let engine = policy_protocol_engine("mixed-case-policy", "X-Tenant");
        assert_eq!(
            engine.inner.protocol.as_ref().unwrap().roles["user"]
                .surface
                .trusted_presets,
            vec![ClientTrustedPresetDescriptor {
                name: "X-Tenant".into(),
                codec: "string".into(),
            }]
        );

        let mut session = Session::new();
        session.set("x-roles", "user");
        session.set("x-user-id", "person-1");
        // `operand_to_bind` accepts the normalized lowercase header for this
        // mixed-case policy claim. The cache-scope envelope must expose the
        // same resolved value or client policy evaluation would fail closed.
        session.set("x-tenant", "tenant-1");
        let response = engine
            .execute(&session, Request::new("{ __typename }"))
            .await;
        assert_eq!(
            distributed_extension(&response)["trustedPresets"],
            serde_json::json!([
                {"name": "X-Tenant", "codec": "string", "value": "tenant-1"}
            ])
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn required_presets_reject_query_and_stream_without_internal_errors() {
        let mut engine = preset_protocol_engine();
        Arc::get_mut(&mut engine.inner)
            .unwrap()
            .protocol
            .as_mut()
            .unwrap()
            .roles
            .get_mut("user")
            .unwrap()
            .surface
            .trusted_presets = vec![ClientTrustedPresetDescriptor {
            name: "x-required-number".into(),
            codec: "int32".into(),
        }];
        for value in [None, Some("not-a-number"), Some("01"), Some("2147483648")] {
            let mut session = Session::new();
            session.set("x-roles", "user");
            if let Some(value) = value {
                session.set("x-required-number", value);
            }
            let query = engine
                .execute(&session, Request::new("{ __typename }"))
                .await;
            let streamed = engine
                .execute_stream(&session, Request::new("{ __typename }"))
                .collect::<Vec<_>>()
                .await;
            assert_eq!(streamed.len(), 1);
            for response in std::iter::once(query).chain(streamed) {
                assert_eq!(response.errors.len(), 1);
                let error = serde_json::to_value(&response.errors[0]).unwrap();
                assert_eq!(error["extensions"]["code"], "BAD_REQUEST", "{error}");
                assert_eq!(
                    error["message"],
                    "required session input is missing or invalid"
                );
                assert_eq!(response.data, async_graphql::Value::Null);
                assert!(!response.extensions.contains_key("distributed"));
            }
        }
        let mut valid = Session::new();
        valid.set("x-roles", "user");
        valid.set("x-required-number", "42");
        let response = engine.execute(&valid, Request::new("{ __typename }")).await;
        assert!(!response.is_err(), "{:?}", response.errors);
        assert_eq!(
            distributed_extension(&response)["trustedPresets"][0]["value"],
            42
        );
        let responses = engine
            .execute_stream(&valid, Request::new("{ __typename }"))
            .collect::<Vec<_>>()
            .await;
        assert_eq!(responses.len(), 1);
        assert!(!responses[0].is_err());
        assert_eq!(
            distributed_extension(&responses[0])["trustedPresets"][0]["value"],
            42
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn cache_scope_tracks_only_relevant_claims_and_private_policy() {
        use crate::command_dispatch::VerifiedPrincipal;

        let engine = policy_protocol_engine("public/graphql", "x-tenant");
        let principal = VerifiedPrincipal::test_oidc(
            "https://issuer.example",
            "principal-a",
            &["orders-service"],
        );
        let mut session = Session::new();
        session.set("x-roles", "user");
        session.set("x-user-id", "user-a");
        session.set("x-tenant", "tenant-a");
        session.set("x-organization", "organization-a");
        let response = engine
            .execute(
                &session,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        let envelope = distributed_extension(&response);

        let mut irrelevant = session.clone();
        irrelevant.set("cookie", "rotated-cookie");
        irrelevant.set("x-organization", "organization-b");
        let response = engine
            .execute(
                &irrelevant,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        assert_eq!(
            envelope["cacheScope"],
            distributed_extension(&response)["cacheScope"]
        );

        let mut other_tenant = session.clone();
        other_tenant.set("x-tenant", "tenant-b");
        let response = engine
            .execute(
                &other_tenant,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        assert_ne!(
            envelope["cacheScope"],
            distributed_extension(&response)["cacheScope"]
        );

        let other_policy = policy_protocol_engine("public/graphql", "x-organization");
        let response = other_policy
            .execute(
                &session,
                Request::new("{ __typename }").data(principal.clone()),
            )
            .await;
        assert_ne!(
            envelope["cacheScope"],
            distributed_extension(&response)["cacheScope"]
        );

        let mut anonymous = session;
        anonymous.set("x-roles", "anonymous");
        let response = engine
            .execute(&anonymous, Request::new("{ __typename }").data(principal))
            .await;
        assert_ne!(
            envelope["cacheScope"],
            distributed_extension(&response)["cacheScope"]
        );
    }

    /// A handler may go by any of it, so a command that somebody has prepared in one
    /// organization is not for their session in another.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn the_cache_scope_has_all_that_a_token_puts_into_a_session() {
        let token = serde_json::json!({
            "sub": "ada", "roles": ["user"], "email": "ada@one.example", "org_id": "one"
        });
        let session = crate::graphql::map_claims_to_session(&token, &Default::default()).unwrap();
        let engine = protocol_engine("public/graphql");
        let scope = async |session: &Session| {
            let response = engine
                .execute(session, Request::new("{ __typename }"))
                .await;
            distributed_extension(&response)["cacheScope"].clone()
        };
        let here = scope(&session).await;
        let (_, of_an_application) = role_authorization_info_for_roles(
            "application",
            &["user".to_string()],
            &BTreeMap::new(),
            &[],
        )
        .unwrap();
        let names = session.variables().keys().collect::<BTreeSet<_>>();
        assert_eq!(names.len(), 4, "{names:?}");
        // The roles have a place of their own in it.
        for name in names.into_iter().filter(|name| *name != ROLE_KEY) {
            let mut elsewhere = session.clone();
            elsewhere.set(name, "other");
            assert_ne!(scope(&elsewhere).await, here, "{name}");
            assert!(of_an_application.contains(name), "{name}");
        }
    }

    /// A client that keeps something for later asks by it, and by the user, whether this is
    /// the same session again, with whatever rights, or another one.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn an_answer_names_the_tenant_of_its_user_which_nothing_else_changes() {
        let named = async |engine: &GraphqlEngine, variables: &[&str], claims: &[&str]| {
            let mut session = Session::new();
            session.set("x-roles", "user");
            for variable in variables {
                let (name, value) = variable.split_once('=').unwrap();
                session.set(name, value);
            }
            let claims = claims.iter().map(|claim| {
                let (path, value) = claim.split_once('=').unwrap();
                (path.to_string(), serde_json::json!(value))
            });
            let mut request = Request::new("{ __typename }").data(VerifiedPrincipal::oidc(
                "https://issuer.example".into(),
                "ada".into(),
                Vec::new(),
                claims.collect(),
                None,
            ));
            // Also where it is not the session that the request was prepared for.
            if session.get("elsewhere").is_some() {
                let scope = async_graphql::value!({ "cacheScope": "v1.cache-scope.other" });
                request.extensions.insert("distributed".into(), scope);
            }
            let envelope = distributed_extension(&engine.execute(&session, request).await);
            (envelope["tenant"].clone(), envelope["cacheScope"].clone())
        };
        let engine = protocol_engine("public/graphql");
        let ada = ["x-user-id=ada", "x-org-id=north"];
        let (tenant, scope) = named(&engine, &ada, &[]).await;
        assert!(OpaqueProtocolToken::parse(tenant.as_str().unwrap()).is_ok());
        let refused = named(&engine, &[&ada[..], &["elsewhere=yes"]].concat(), &[]).await;
        assert_eq!(refused, (tenant.clone(), scope.clone()));

        // Other rights, another email, and a deployment with another policy.
        let other_policy = policy_protocol_engine("public/graphql", "x-region");
        for (engine, more) in [
            (&engine, "x-roles=anonymous"),
            (&engine, "x-email=ada@south.example"),
            (&other_policy, "x-region=eu"),
        ] {
            let (same, other) = named(engine, &[&ada[..], &[more]].concat(), &[]).await;
            assert_eq!(same, tenant, "{more}");
            assert_ne!(other, scope, "{more}");
        }

        // Each of what tells a tenant does.
        let mut tenants = vec![tenant.to_string()];
        for (variables, claims) in [
            (&["x-user-id=ada", "x-org-id=south"][..], &[][..]),
            (&ada, &["region=eu"]),
            (&ada, &["region=us"]),
            (&["x-user-id=ada"], &["region=eu"]),
            (&["x-user-id=ada"], &["org=eu"]),
        ] {
            let (tenant, _) = named(&engine, variables, claims).await;
            assert!(tenant.is_string(), "{variables:?} {claims:?}");
            tenants.push(tenant.to_string());
        }
        assert_eq!(
            tenants.iter().collect::<BTreeSet<_>>().len(),
            6,
            "{tenants:?}"
        );

        for none in [
            &["x-user-id=ada"][..],
            &["x-user-id=ada", "x-org-id="],
            &["x-org-id=north"],
        ] {
            assert!(named(&engine, none, &[]).await.0.is_null(), "{none:?}");
        }
    }

    #[cfg(feature = "sqlite")]
    const ELSEWHERE: &str = "v1.cache-scope.of-somebody-else";

    /// What a request is answered that was prepared in some other session, that of `scope`.
    #[cfg(feature = "sqlite")]
    async fn refusal_of_another_session(
        engine: &GraphqlEngine,
        document: &str,
        scope: &str,
    ) -> Response {
        let mut session = Session::new();
        session.set("x-roles", "user");
        session.set("x-user-id", "ada");
        session.set("x-region", "eu");
        let mut request = Request::new(document);
        request.extensions.insert(
            "distributed".into(),
            async_graphql::value!({ "cacheScope": scope }),
        );
        let mut answers = engine.execute_stream(&session, request);
        let refused = answers.next().await.expect("an answer");
        assert!(answers.next().await.is_none());
        let error = serde_json::to_value(&refused.errors[0]).unwrap();
        assert_eq!(error["extensions"]["code"], "SESSION_CHANGED");
        refused
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn a_subscription_for_another_session_is_refused_too() {
        let engine = protocol_engine("public/graphql");
        for document in [
            "subscription { orders { order_id } }",
            "query { orders { order_id } }",
        ] {
            let refused = refusal_of_another_session(&engine, document, ELSEWHERE).await;
            assert!(distributed_extension(&refused)["cacheScope"].is_string());
        }
    }

    /// So a page of the version before can tell that it says nothing of what it shows.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn a_later_version_refuses_in_the_name_of_its_own_schema() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let before = policy_protocol_engine("public/graphql", "x-region");
        // Its users do not see one of the columns any more.
        let later = policy_protocol_engine_on(pool, "public/graphql", "x-region", false);
        let schema = |engine: &GraphqlEngine| {
            let surface = engine.client_surface_for_role("user").unwrap();
            surface.manifest().unwrap().schema_fingerprint
        };
        assert_ne!(schema(&before), schema(&later));

        let document = "query { orders { order_id } }";
        let refused = refusal_of_another_session(&before, document, ELSEWHERE).await;
        let session = distributed_extension(&refused);
        let scope = session["cacheScope"].as_str().unwrap();
        let refused = refusal_of_another_session(&later, document, scope).await;
        let arrived = distributed_extension(&refused);
        assert_eq!(arrived["schemaHash"], schema(&later));
        assert_eq!(arrived["user"], session["user"]);
    }

    /// It has no scopes, so the one that the request names is not that of its session.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn an_engine_that_cannot_tell_whose_session_it_is_refuses_a_request_that_names_one() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .build()
            .unwrap();
        let document = "query { orders { order_id } }";
        let refused = refusal_of_another_session(&engine, document, ELSEWHERE).await;
        assert!(!refused.extensions.contains_key("distributed"));
    }

    /// What two tenants are answered under one policy: the rows, and the scope
    /// that the gateway's answer cache, its shared requests and the clients'
    /// stored copies tell them apart by.
    #[cfg(feature = "sqlite")]
    async fn answers_of_two_tenants(
        claim_key: &str,
        policy_column_granted: bool,
    ) -> [(serde_json::Value, serde_json::Value); 2] {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        for statement in [
            "CREATE TABLE orders (order_id TEXT PRIMARY KEY, status TEXT, metadata TEXT, \
             _sourced_version INTEGER)",
            "INSERT INTO orders VALUES ('of-a', 'tenant-a', '{}', 1), ('of-b', 'tenant-b', '{}', 1)",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        let engine =
            policy_protocol_engine_on(pool, "public/graphql", claim_key, policy_column_granted);
        let mut answers = Vec::new();
        for tenant in ["tenant-a", "tenant-b"] {
            let mut session = Session::new();
            session.set("x-roles", "user");
            // An HTTP request's header names are always lower case.
            session.set("x-tenant", tenant);
            let response = engine
                .execute(&session, Request::new("{ orders { order_id } }"))
                .await;
            assert!(!response.is_err(), "{:?}", response.errors);
            answers.push((
                response.data.clone().into_json().unwrap(),
                distributed_extension(&response)["cacheScope"].clone(),
            ));
        }
        answers.try_into().unwrap()
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn answers_that_differ_by_a_claim_have_different_cache_scopes() {
        for (claim_key, policy_column_granted) in
            [("x-tenant", true), ("x-tenant", false), ("X-Tenant", true)]
        {
            let [(rows_a, scope_a), (rows_b, scope_b)] =
                answers_of_two_tenants(claim_key, policy_column_granted).await;
            assert_ne!(rows_a, rows_b);
            assert_ne!(scope_a, scope_b);
        }
    }

    /// A policy over a column that the role may not read exports no preset, so
    /// the claim alone tells the tenants apart. No header keeps its capitals.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn a_hidden_policy_with_an_upper_case_claim_has_a_cache_scope_per_value() {
        let [(rows_a, scope_a), (rows_b, scope_b)] =
            answers_of_two_tenants("X-Tenant", false).await;
        assert_ne!(rows_a, rows_b);
        assert_ne!(scope_a, scope_b, "one scope for the rows of two tenants");
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn protocol_stream_uses_one_request_accumulator_and_raw_engine_has_no_envelope() {
        use crate::command_dispatch::VerifiedPrincipal;

        let engine = protocol_engine("public/graphql");
        let mut session = Session::new();
        session.set("x-roles", "user");
        let principal = VerifiedPrincipal::test_oidc(
            "https://issuer.example",
            "principal-a",
            &["orders-service"],
        );
        let mut responses =
            engine.execute_stream(&session, Request::new("{ __typename }").data(principal));
        let response = responses.next().await.expect("one query response");
        assert!(response.extensions.contains_key("distributed"));
        assert!(responses.next().await.is_none());

        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let raw = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .build()
            .unwrap();
        let response = raw.execute(&session, Request::new("{ __typename }")).await;
        assert!(!response.extensions.contains_key("distributed"));
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn protocol_configuration_requires_real_key_and_service_identity() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let result = GraphqlEngine::builder(pool.clone())
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .service_id("orders-service")
            .protocol_token_key([0; 32])
            .build();
        let error = match result {
            Ok(_) => panic!("all-zero protocol key must fail"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("must not be all zero"));

        let result = GraphqlEngine::builder(pool)
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .protocol_token_key([7; 32])
            .build();
        let error = match result {
            Ok(_) => panic!("protocol key without service identity must fail"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("stable service ID"));
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn one_role_surface_drives_runtime_sdl_manifest_and_limits() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let commands = TypedCommandInventory::from_contracts(&[test_command::<
            ChangeOrderInput,
            ChangeOrderPayload,
        >(
            "order.refresh",
            "orders_refresh",
            &["user"],
        )])
        .unwrap();
        let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .default_limit(7)
            .max_limit(19)
            .client_projectors([SurfaceProjector::new("project_orders")
                .facts(["order.changed"])
                .models(["OrderView"])]);
        builder.command_binding = Some(test_service_binding("orders-service", &commands));
        builder.typed_commands = commands;
        let engine = builder.build().unwrap();

        let stored = engine.surface_for_role("user").unwrap();
        assert_eq!(engine.service_id(), Some("orders-service"));
        let export = engine.client_surface_for_role("user").unwrap();
        assert!(Arc::ptr_eq(&stored, export.surface()));
        let manifest = export.manifest().unwrap();
        assert_eq!(manifest, export.manifest().unwrap());
        assert_eq!(manifest.service_id, "orders-service");
        let static_sdl = engine.ir_sdl_for_role("user").unwrap();
        let runtime_sdl = engine.sdl_for_role("user").unwrap();

        for type_name in [
            "Query",
            "Subscription",
            "Mutation",
            "OrderView",
            "orders_aggregate",
            "orders_aggregate_fields",
        ] {
            assert_eq!(
                type_field_names(&static_sdl, type_name),
                type_field_names(&runtime_sdl, type_name),
                "runtime/static field drift for {type_name}"
            );
        }

        let query_roots: BTreeSet<String> = manifest
            .roots
            .iter()
            .filter(|root| root.operation == ClientRootOperation::Query)
            .map(|root| root.name.clone())
            .collect();
        let subscription_roots: BTreeSet<String> = manifest
            .roots
            .iter()
            .filter(|root| root.operation == ClientRootOperation::Subscription)
            .map(|root| root.name.clone())
            .collect();
        let runtime_query_roots = type_field_names(&runtime_sdl, "Query")
            .into_iter()
            .filter(|field| field != "commandStatus")
            .collect();
        assert_eq!(query_roots, runtime_query_roots);
        assert_eq!(
            subscription_roots,
            type_field_names(&runtime_sdl, "Subscription")
        );
        assert_eq!(manifest.commands.len(), 1);
        assert_eq!(manifest.commands[0].name, "order.refresh");
        assert_eq!(
            manifest
                .protocol_operations
                .command_status
                .as_ref()
                .unwrap()
                .name,
            "Distributed_CommandStatus"
        );
        assert_eq!(
            type_field_names(&runtime_sdl, "Mutation"),
            BTreeSet::from(["orders_refresh".into()])
        );
        assert_eq!(
            manifest.models[0]
                .fields
                .iter()
                .map(|field| field.name.clone())
                .collect::<BTreeSet<_>>(),
            type_field_names(&runtime_sdl, "OrderView")
        );
        assert_eq!(subscription_roots, BTreeSet::from(["orders".into()]));
        assert!(!runtime_sdl.contains("type Subscription {\n\torders_by_pk"));

        let list = manifest
            .roots
            .iter()
            .find(|root| root.id == "query:orders")
            .unwrap();
        assert_eq!(list.pagination.as_ref().unwrap().default_limit, 7);
        assert_eq!(list.pagination.as_ref().unwrap().max_limit, 19);
        assert_eq!(manifest.projectors[0].name, "project_orders");
        let runtime_json = input_field_names(&runtime_sdl, "JSON_comparison_exp");
        assert_eq!(
            runtime_json,
            input_field_names(&static_sdl, "JSON_comparison_exp")
        );
        let metadata_ops: BTreeSet<String> = list
            .filter
            .as_ref()
            .unwrap()
            .fields
            .iter()
            .find(|field| field.name == "metadata")
            .unwrap()
            .operators
            .iter()
            .cloned()
            .collect();
        assert_eq!(metadata_ops, runtime_json);
        for forbidden in ["_contains", "_contained_in", "_has_key"] {
            assert!(!metadata_ops.contains(forbidden));
        }
        assert_digest(&manifest.schema_fingerprint);
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn manual_engine_client_export_requires_explicit_service_id() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let engine = GraphqlEngine::builder(pool)
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .register_schema_exposed(orders())
            .unwrap()
            .roles(&["user"])
            .grant_all("user")
            .build()
            .unwrap();

        let error = engine.client_surface_for_role("user").unwrap_err();
        assert!(error
            .to_string()
            .contains("GraphqlEngineBuilder::service_id"));
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn empty_role_static_runtime_and_manifest_are_truthful() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["empty"])
            .build()
            .unwrap();

        let static_sdl = engine.ir_sdl_for_role("empty").unwrap();
        let runtime_sdl = engine.sdl_for_role("empty").unwrap();
        assert_eq!(
            type_field_names(&static_sdl, "Query"),
            BTreeSet::from(["_empty".into()])
        );
        assert_eq!(
            type_field_names(&static_sdl, "Query"),
            type_field_names(&runtime_sdl, "Query")
        );
        let manifest = engine.client_manifest_for_role("empty").unwrap();
        assert!(manifest.roots.is_empty());
        assert!(!manifest.capabilities.live_queries);
    }

    #[cfg(feature = "postgres")]
    #[tokio::test]
    async fn postgres_role_surface_drives_runtime_sdl_and_manifest() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@localhost/distributed_test")
            .unwrap();
        let project = ReadModelCatalog::new("orders-service").table_schema(orders());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .grant_all("user")
            .default_limit(7)
            .max_limit(19)
            .build()
            .unwrap();

        let export = engine.client_surface_for_role("user").unwrap();
        let manifest = export.manifest().unwrap();
        assert_eq!(manifest, export.manifest().unwrap());
        let static_sdl = engine.ir_sdl_for_role("user").unwrap();
        let runtime_sdl = engine.sdl_for_role("user").unwrap();
        for type_name in [
            "Query",
            "Subscription",
            "OrderView",
            "orders_aggregate",
            "orders_aggregate_fields",
        ] {
            assert_eq!(
                type_field_names(&static_sdl, type_name),
                type_field_names(&runtime_sdl, type_name),
                "Postgres runtime/static field drift for {type_name}"
            );
        }

        let query_roots: BTreeSet<String> = manifest
            .roots
            .iter()
            .filter(|root| root.operation == ClientRootOperation::Query)
            .map(|root| root.name.clone())
            .collect();
        let runtime_query_roots = type_field_names(&runtime_sdl, "Query")
            .into_iter()
            .filter(|field| field != "commandStatus")
            .collect();
        assert_eq!(query_roots, runtime_query_roots);
        assert_eq!(
            manifest.models[0]
                .fields
                .iter()
                .map(|field| field.name.clone())
                .collect::<BTreeSet<_>>(),
            type_field_names(&runtime_sdl, "OrderView")
        );

        let runtime_json = input_field_names(&runtime_sdl, "JSON_comparison_exp");
        assert_eq!(
            runtime_json,
            input_field_names(&static_sdl, "JSON_comparison_exp")
        );
        let metadata_ops: BTreeSet<String> = manifest
            .roots
            .iter()
            .find(|root| root.id == "query:orders")
            .unwrap()
            .filter
            .as_ref()
            .unwrap()
            .fields
            .iter()
            .find(|field| field.name == "metadata")
            .unwrap()
            .operators
            .iter()
            .cloned()
            .collect();
        // The client contract is dialect-neutral: every operator it offers is
        // accepted by this runtime, and the Postgres-only `jsonb` operators
        // stay on the GraphQL schema for raw GraphQL but out of the manifest,
        // so its schema hash equals a SQLite deployment's.
        assert!(metadata_ops.is_subset(&runtime_json));
        for postgres_only in ["_contains", "_contained_in", "_has_key"] {
            assert!(runtime_json.contains(postgres_only));
            assert!(!metadata_ops.contains(postgres_only));
        }
        assert_eq!(manifest.service_id, "orders-service");
        assert_digest(&manifest.schema_fingerprint);
    }

    fn customers() -> TableSchema {
        TableSchema {
            model_name: "CustomerView".into(),
            table_name: "customers".into(),
            columns: vec![
                TableColumn {
                    primary_key: true,
                    ..TableColumn::new("customer_id", "customer_id", ColumnType::Text)
                },
                TableColumn::new("display_name", "display_name", ColumnType::Text),
                TableColumn::new("internal_note", "internal_note", ColumnType::Text),
            ],
            primary_key: PrimaryKey::new(["customer_id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        }
    }

    fn type_field(
        name: &str,
        type_name: &str,
        nullable: bool,
        list: bool,
        nested: Option<CommandTypeDef>,
    ) -> CommandTypeField {
        CommandTypeField {
            unsigned_integer: None,
            name: name.into(),
            type_name: type_name.into(),
            nullable,
            list,
            item_nullable: false,
            nested: nested.map(Box::new),
            json_type: None,
        }
    }

    struct ChangeOrderInput;

    impl CommandInputType for ChangeOrderInput {
        fn command_type() -> CommandTypeDef {
            let patch = CommandTypeDef::new(
                "OrderPatchInput",
                vec![
                    type_field("status", "String", false, false, None),
                    type_field("metadata", "JSON", true, false, None),
                ],
            );
            CommandTypeDef::new(
                "ChangeOrderInput",
                vec![
                    type_field("patch", "OrderPatchInput", false, false, Some(patch)),
                    type_field("order_id", "String", false, false, None),
                ],
            )
        }
    }

    struct ChangeOrderPayload;

    impl CommandOutputType for ChangeOrderPayload {
        fn command_type() -> CommandTypeDef {
            let changed_order = CommandTypeDef::new(
                "ChangedOrder",
                vec![
                    type_field("status", "String", false, false, None),
                    type_field("order_id", "String", false, false, None),
                ],
            );
            CommandTypeDef::new(
                "ChangeOrderPayload",
                vec![
                    type_field("warnings", "String", true, true, None),
                    type_field("order", "ChangedOrder", false, false, Some(changed_order)),
                    type_field("accepted", "Boolean", false, false, None),
                ],
            )
        }
    }

    fn matrix_project() -> ReadModelCatalog {
        ReadModelCatalog::new("acceptance-service")
            .table_schema(orders())
            .table_schema(customers())
    }

    fn matrix_commands() -> TypedCommandInventory {
        TypedCommandInventory::from_contracts(&[
            test_command::<ChangeOrderInput, ChangeOrderPayload>(
                "order.change",
                "orders_change",
                &["restricted", "admin"],
            ),
            test_command::<ChangeOrderInput, ChangeOrderPayload>(
                "order.force_archive",
                "orders_force_archive",
                &["admin"],
            ),
        ])
        .unwrap()
    }

    fn matrix_projectors() -> Vec<SurfaceProjector> {
        vec![
            SurfaceProjector::new("project_customers")
                .facts(["customer.changed"])
                .models(["CustomerView"]),
            SurfaceProjector::new("project_orders")
                .facts(["order.changed"])
                .models(["OrderView"]),
        ]
    }

    fn restricted_read() -> ReadPermission {
        read()
            .columns(["order_id", "status"])
            .rows(col("status").eq("OPEN"))
            .limit(5)
    }

    fn insert_permission(
        builder: &mut GraphqlEngineBuilder,
        model: &str,
        role: &str,
        permission: ReadPermission,
    ) {
        assert!(builder
            .permissions
            .entry(role.into())
            .or_default()
            .insert(model.into(), permission)
            .is_none());
    }

    fn matrix_engine(pool: GraphqlPool) -> GraphqlEngine {
        let project = matrix_project();
        let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["restricted", "admin"])
            .default_limit(11)
            .max_limit(23)
            .client_projectors(matrix_projectors());
        let commands = matrix_commands();
        builder.command_binding = Some(test_service_binding("acceptance-service", &commands));
        builder.typed_commands = commands;
        insert_permission(&mut builder, "OrderView", "restricted", restricted_read());
        insert_permission(
            &mut builder,
            "OrderView",
            "admin",
            read().all_columns().aggregations(),
        );
        insert_permission(
            &mut builder,
            "CustomerView",
            "admin",
            read().all_columns().aggregations(),
        );
        builder.build().unwrap()
    }

    fn independent_manifest(dialect: SurfaceDialect, role: &str) -> DistributedClientManifest {
        let project = matrix_project();
        let options = SurfaceOptions {
            dialect,
            aggregates: true,
            subscriptions: true,
            default_limit: 11,
            max_limit: 23,
        };
        let commands = matrix_commands();
        let full = build_surface(&project.tables, &options)
            .unwrap()
            .with_typed_commands(&commands)
            .unwrap()
            .with_service_binding(Some(test_service_binding("acceptance-service", &commands)))
            .with_projectors(matrix_projectors())
            .unwrap();
        let grants = match role {
            "restricted" => BTreeMap::from([(
                "OrderView".into(),
                read()
                    .columns(["order_id", "status"])
                    .rows(col("status").eq("OPEN"))
                    .limit(5),
            )]),
            "admin" => BTreeMap::from([
                ("OrderView".into(), read().all_columns().aggregations()),
                ("CustomerView".into(), read().all_columns().aggregations()),
            ]),
            other => panic!("unexpected matrix role `{other}`"),
        };
        let selected = surface_for_role(&full, role, &grants).unwrap();
        DistributedClientSurfaceExport::from_selected(project.name.clone(), selected)
            .unwrap()
            .manifest()
            .unwrap()
    }

    fn definition_inventory(sdl: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut inventory: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut current: Option<String> = None;
        for line in sdl.lines() {
            let line = line.trim();
            if current.is_none() {
                let declaration = line
                    .strip_prefix("type ")
                    .or_else(|| line.strip_prefix("input "));
                if let Some(declaration) = declaration {
                    if line.contains('{') {
                        let name = declaration
                            .split([' ', '{'])
                            .next()
                            .expect("definition name")
                            .to_string();
                        inventory.entry(name.clone()).or_default();
                        current = Some(name);
                    }
                }
                continue;
            }
            if line == "}" {
                current = None;
                continue;
            }
            if line.is_empty() || line.starts_with('#') || line.starts_with('"') {
                continue;
            }
            let field = line
                .split(['(', ':'])
                .next()
                .map(str::trim)
                .filter(|field| !field.is_empty());
            if let (Some(definition), Some(field)) = (&current, field) {
                inventory
                    .get_mut(definition)
                    .expect("current definition")
                    .insert(field.into());
            }
        }
        inventory
    }

    /// A content digest as the protocol writes them. Its value is pinned by
    /// comparing independent builds, not by a golden constant.
    fn assert_digest(digest: &str) {
        let hex = digest.strip_prefix("sha256:").unwrap_or_default();
        assert!(
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "not a sha256 digest: {digest}"
        );
    }

    async fn assert_role_matrix(engine: &GraphqlEngine, dialect: SurfaceDialect, role: &str) {
        let stored = engine.surface_for_role(role).unwrap();
        let export = engine.client_surface_for_role(role).unwrap();
        assert!(Arc::ptr_eq(&stored, export.surface()));
        let manifest = export.manifest().unwrap();
        assert_eq!(manifest, export.manifest().unwrap());
        assert_eq!(manifest, independent_manifest(dialect, role));

        let static_sdl = engine.ir_sdl_for_role(role).unwrap();
        let runtime_sdl = engine.sdl_for_role(role).unwrap();
        assert_eq!(
            definition_inventory(&static_sdl),
            definition_inventory(&runtime_sdl),
            "runtime/static definition drift for role `{role}`"
        );

        let query_roots: BTreeSet<String> = manifest
            .roots
            .iter()
            .filter(|root| root.operation == ClientRootOperation::Query)
            .map(|root| root.name.clone())
            .collect();
        let subscription_roots: BTreeSet<String> = manifest
            .roots
            .iter()
            .filter(|root| root.operation == ClientRootOperation::Subscription)
            .map(|root| root.name.clone())
            .collect();
        let runtime_read_roots = type_field_names(&runtime_sdl, "Query")
            .into_iter()
            .filter(|field| field != "commandStatus")
            .collect::<BTreeSet<_>>();
        assert_eq!(query_roots, runtime_read_roots);
        assert_eq!(
            subscription_roots,
            type_field_names(&runtime_sdl, "Subscription")
        );
        let expected_commands = if role == "admin" { 2 } else { 1 };
        assert_eq!(manifest.commands.len(), expected_commands);
        assert_eq!(
            manifest
                .protocol_operations
                .command_status
                .as_ref()
                .unwrap()
                .name,
            "Distributed_CommandStatus"
        );
        for model in &manifest.models {
            let expected_fields: BTreeSet<String> = model
                .fields
                .iter()
                .map(|field| field.name.clone())
                .chain(model.relationships.iter().flat_map(|relationship| {
                    std::iter::once(relationship.name.clone()).chain(
                        relationship
                            .aggregate
                            .iter()
                            .map(|aggregate| aggregate.name.clone()),
                    )
                }))
                .collect();
            assert_eq!(
                expected_fields,
                type_field_names(&static_sdl, &model.typename),
                "manifest/static model drift for {}",
                model.typename
            );
            assert_eq!(
                expected_fields,
                type_field_names(&runtime_sdl, &model.typename),
                "manifest/runtime model drift for {}",
                model.typename
            );
        }

        let model_ids: BTreeSet<_> = manifest
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect();
        let command_names: BTreeSet<_> = manifest
            .commands
            .iter()
            .map(|command| command.name.as_str())
            .collect();
        let projector_names: BTreeSet<_> = manifest
            .projectors
            .iter()
            .map(|projector| projector.name.as_str())
            .collect();
        match role {
            "restricted" => {
                assert_eq!(model_ids, BTreeSet::from(["OrderView"]));
                assert_eq!(command_names, BTreeSet::from(["order.change"]));
                assert_eq!(
                    type_field_names(&runtime_sdl, "Mutation"),
                    BTreeSet::from(["orders_change".into()])
                );
                assert_eq!(projector_names, BTreeSet::from(["project_orders"]));
                assert!(!query_roots.contains("orders_aggregate"));
                assert_eq!(manifest.models[0].fields.len(), 2);
                assert_eq!(
                    manifest
                        .roots
                        .iter()
                        .find(|root| root.id == "query:orders")
                        .unwrap()
                        .pagination
                        .as_ref()
                        .unwrap()
                        .default_limit,
                    5
                );
            }
            "admin" => {
                assert_eq!(model_ids, BTreeSet::from(["CustomerView", "OrderView"]));
                assert_eq!(
                    command_names,
                    BTreeSet::from(["order.change", "order.force_archive"])
                );
                assert_eq!(
                    type_field_names(&runtime_sdl, "Mutation"),
                    BTreeSet::from(["orders_change".into(), "orders_force_archive".into()])
                );
                assert_eq!(
                    projector_names,
                    BTreeSet::from(["project_customers", "project_orders"])
                );
                assert!(query_roots.contains("customers_aggregate"));
                assert!(query_roots.contains("orders_aggregate"));
            }
            other => panic!("unexpected matrix role `{other}`"),
        }

        // The manifest equals one built independently from the same inputs
        // (above), so its fingerprint is stable across builds.
        assert_digest(&manifest.schema_fingerprint);
    }

    async fn assert_nested_command_validates(engine: &GraphqlEngine) {
        let operation = "mutation Client_orders_change($commandId: ID!, $input: ChangeOrderInput!) { orders_change(commandId: $commandId, input: $input) { accepted order { order_id status } warnings } }";
        async_graphql::parser::parse_query(operation)
            .expect("generated command operation must parse");

        let request = Request::new(operation).variables(async_graphql::Variables::from_json(
            serde_json::json!({
                "commandId": "0190a000-0000-7000-8000-000000000042",
                "input": {
                    "order_id": "order-1",
                    "patch": {
                        "metadata": {"source": "acceptance"},
                        "status": "READY"
                    }
                }
            }),
        ));
        let mut session = Session::new();
        session.set("x-roles", "admin");
        let response = engine.execute(&session, request).await;
        assert_eq!(response.errors.len(), 1, "{response:?}");
        assert_eq!(
            response.errors[0].message,
            "command host not configured (use graphql_router_with_host or graphql_router_with_service)"
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn sqlite_restricted_admin_full_artifact_matrix() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let engine = matrix_engine(pool.into());
        assert_role_matrix(&engine, SurfaceDialect::Sqlite, "restricted").await;
        assert_role_matrix(&engine, SurfaceDialect::Sqlite, "admin").await;
        assert_nested_command_validates(&engine).await;
    }

    #[cfg(feature = "postgres")]
    #[tokio::test]
    async fn postgres_restricted_admin_full_artifact_matrix() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@localhost/distributed_test")
            .unwrap();
        let engine = matrix_engine(pool.into());
        assert_role_matrix(&engine, SurfaceDialect::Postgres, "restricted").await;
        assert_role_matrix(&engine, SurfaceDialect::Postgres, "admin").await;
        assert_nested_command_validates(&engine).await;
    }

    #[cfg(feature = "sqlite")]
    fn composite_records() -> TableSchema {
        TableSchema {
            model_name: "CompositeRecord".into(),
            table_name: "composite_records".into(),
            columns: vec![
                TableColumn {
                    primary_key: true,
                    ..TableColumn::new("tenant_id", "tenant_id", ColumnType::Text)
                },
                TableColumn {
                    primary_key: true,
                    ..TableColumn::new("record_id", "record_id", ColumnType::Text)
                },
                TableColumn::new("value", "value", ColumnType::Text),
            ],
            primary_key: PrimaryKey::new(["tenant_id", "record_id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        }
    }

    #[cfg(feature = "sqlite")]
    fn root_arguments(sdl: &str, field: &str) -> BTreeMap<String, String> {
        let marker = format!("{field}(");
        let arguments = sdl
            .split_once(&marker)
            .unwrap_or_else(|| panic!("missing root field `{field}` in SDL:\n{sdl}"))
            .1
            .split_once(')')
            .expect("root arguments should close")
            .0;
        arguments
            .split(',')
            .filter_map(|argument| argument.trim().split_once(':'))
            .map(|(name, ty)| (name.trim().to_string(), ty.trim().to_string()))
            .collect()
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn isolated_composite_key_root_has_runtime_static_manifest_parity() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE composite_records (\
                tenant_id TEXT NOT NULL, \
                record_id TEXT NOT NULL, \
                value TEXT NOT NULL, \
                PRIMARY KEY (tenant_id, record_id)\
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO composite_records (tenant_id, record_id, value) VALUES \
                ('tenant-a', 'record-1', 'first'), \
                ('tenant-a', 'record-2', 'second')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let project = ReadModelCatalog::new("composite-service").table_schema(composite_records());
        let engine = GraphqlEngine::from_schema_catalog(&project, pool.clone())
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["admin"])
            .grant_all("admin")
            .build()
            .unwrap();
        let static_sdl = engine.ir_sdl_for_role("admin").unwrap();
        let runtime_sdl = engine.sdl_for_role("admin").unwrap();
        let manifest = engine.client_manifest_for_role("admin").unwrap();
        let by_pk = manifest
            .roots
            .iter()
            .find(|root| root.id == "query:composite_records_by_pk")
            .unwrap();
        assert_eq!(
            by_pk
                .arguments
                .iter()
                .map(|argument| argument.name.as_str())
                .collect::<Vec<_>>(),
            vec!["tenant_id", "record_id"]
        );
        let manifest_arguments: BTreeMap<String, String> = by_pk
            .arguments
            .iter()
            .map(|argument| {
                let mut ty = if argument.list {
                    format!("[{}!]", argument.type_name)
                } else {
                    argument.type_name.clone()
                };
                if !argument.nullable {
                    ty.push('!');
                }
                (argument.name.clone(), ty)
            })
            .collect();
        assert_eq!(
            manifest_arguments,
            BTreeMap::from([
                ("record_id".into(), "String!".into()),
                ("tenant_id".into(), "String!".into()),
            ])
        );
        assert_eq!(
            manifest_arguments,
            root_arguments(&static_sdl, "composite_records_by_pk")
        );
        assert_eq!(
            manifest_arguments,
            root_arguments(&runtime_sdl, "composite_records_by_pk")
        );
        let ModelNormalization::Normalized { fields, encoding } = &manifest.models[0].normalization
        else {
            panic!("isolated composite key must be normalized")
        };
        assert_eq!(
            fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            vec!["tenant_id", "record_id"]
        );
        assert_eq!(encoding, "canonical_json_tuple_v1");

        let mut session = Session::new();
        session.set("x-roles", "admin");
        let response = engine
            .execute(
                &session,
                Request::new(
                    r#"{
                        selected: composite_records_by_pk(
                            tenant_id: "tenant-a"
                            record_id: "record-2"
                        ) {
                            tenant_id
                            record_id
                            value
                        }
                        missing: composite_records_by_pk(
                            tenant_id: "tenant-a"
                            record_id: "record-missing"
                        ) {
                            tenant_id
                            record_id
                            value
                        }
                    }"#,
                ),
            )
            .await;
        assert!(response.errors.is_empty(), "{response:?}");
        assert_eq!(
            response.data.into_json().unwrap(),
            serde_json::json!({
                "selected": {
                    "tenant_id": "tenant-a",
                    "record_id": "record-2",
                    "value": "second"
                },
                "missing": null
            })
        );
    }

    #[cfg(feature = "sqlite")]
    fn policy_parents() -> TableSchema {
        TableSchema {
            model_name: "PolicyParentView".into(),
            table_name: "policy_parents".into(),
            columns: vec![TableColumn {
                primary_key: true,
                ..TableColumn::new("parent_id", "parent_id", ColumnType::Text)
            }],
            primary_key: PrimaryKey::new(["parent_id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: vec![RelationshipDef {
                references: None,
                field_name: "children".into(),
                kind: RelationshipKind::HasMany,
                target_model: "PolicyChildView".into(),
                foreign_key: Some("parent_id".into()),
                through: None,
                target_foreign_key: None,
            }],
            kind: TableKind::ReadModel,
        }
    }

    #[cfg(feature = "sqlite")]
    fn policy_children() -> TableSchema {
        TableSchema {
            model_name: "PolicyChildView".into(),
            table_name: "policy_children".into(),
            columns: vec![
                TableColumn {
                    primary_key: true,
                    ..TableColumn::new("child_id", "child_id", ColumnType::Text)
                },
                TableColumn::new("parent_id", "parent_id", ColumnType::Text),
                TableColumn::new("label", "label", ColumnType::Text),
                TableColumn::new("visibility", "visibility", ColumnType::Text),
            ],
            primary_key: PrimaryKey::new(["child_id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        }
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn relationship_where_applies_the_target_models_row_policy() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE policy_parents (parent_id TEXT PRIMARY KEY NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE policy_children (\
                child_id TEXT PRIMARY KEY NOT NULL, \
                parent_id TEXT NOT NULL, \
                label TEXT NOT NULL, \
                visibility TEXT NOT NULL\
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO policy_parents (parent_id) VALUES \
                ('parent-allowed'), \
                ('parent-denied')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO policy_children (child_id, parent_id, label, visibility) VALUES \
                ('child-allowed', 'parent-allowed', 'match', 'allowed'), \
                ('child-denied', 'parent-denied', 'match', 'denied')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let project = ReadModelCatalog::new("relationship-policy-service")
            .table_schema(policy_parents())
            .table_schema(policy_children());
        let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["restricted"]);
        insert_permission(
            &mut builder,
            "PolicyParentView",
            "restricted",
            read().all_columns(),
        );
        insert_permission(
            &mut builder,
            "PolicyChildView",
            "restricted",
            read().all_columns().rows(col("visibility").eq("allowed")),
        );
        let engine = builder.build().unwrap();
        let mut session = Session::new();
        session.set("x-roles", "restricted");

        let response = engine
            .execute(
                &session,
                Request::new(
                    r#"{
                        policy_parents(
                            where: { children: { label: { _eq: "match" } } }
                        ) {
                            parent_id
                        }
                    }"#,
                ),
            )
            .await;

        assert!(response.errors.is_empty(), "{response:?}");
        assert_eq!(
            response.data.into_json().unwrap(),
            serde_json::json!({
                "policy_parents": [
                    {"parent_id": "parent-allowed"}
                ]
            })
        );
    }

    #[cfg(feature = "sqlite")]
    fn metrics() -> TableSchema {
        TableSchema {
            model_name: "MetricView".into(),
            table_name: "metrics".into(),
            columns: vec![
                TableColumn {
                    primary_key: true,
                    ..TableColumn::new("metric_id", "metric_id", ColumnType::Text)
                },
                TableColumn::new("value", "value", ColumnType::Float),
            ],
            primary_key: PrimaryKey::new(["metric_id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        }
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn engine_rejects_non_finite_row_policy_literals_and_accepts_finite_values() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for predicate in [col("value").eq(value), col("value").is_in([value])] {
                let pool = sqlx::sqlite::SqlitePoolOptions::new()
                    .connect_lazy("sqlite::memory:")
                    .unwrap();
                let project = ReadModelCatalog::new("metrics-service").table_schema(metrics());
                let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
                    .unwrap()
                    .identity(crate::graphql::IdentityConfig::dev_headers())
                    .roles(&["restricted"]);
                insert_permission(
                    &mut builder,
                    "MetricView",
                    "restricted",
                    read().all_columns().rows(predicate),
                );
                let error = builder
                    .build()
                    .err()
                    .expect("non-finite row policy literal must fail");
                assert!(error.to_string().contains("must be finite"), "{error}");
            }
        }

        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .unwrap();
        let project = ReadModelCatalog::new("metrics-service").table_schema(metrics());
        let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
            .unwrap()
            .identity(crate::graphql::IdentityConfig::dev_headers())
            .roles(&["restricted"]);
        insert_permission(
            &mut builder,
            "MetricView",
            "restricted",
            read().all_columns().rows(FilterExpr::And(vec![
                col("value").eq(1.25_f64),
                col("value").is_in([-1.25_f64, 0.0, 99.5]),
            ])),
        );
        builder.build().unwrap();
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn engine_rejects_mistyped_cmp_and_every_in_row_policy_literal() {
        let invalid = [
            (
                FilterExpr::Cmp {
                    column: "metric_id".into(),
                    op: crate::graphql::filter::CmpOp::Eq,
                    rhs: crate::graphql::Operand::Lit(crate::graphql::LitValue::Json(
                        serde_json::json!("metric-1"),
                    )),
                },
                "literal kind `json`",
            ),
            (
                FilterExpr::In {
                    column: "value".into(),
                    values: vec![
                        crate::graphql::Operand::from(1.0),
                        crate::graphql::Operand::Lit(crate::graphql::LitValue::Json(
                            serde_json::json!(2.0),
                        )),
                    ],
                    negated: false,
                },
                "IN operand 1",
            ),
            (
                FilterExpr::Cmp {
                    column: "metric_id".into(),
                    op: crate::graphql::filter::CmpOp::HasKey,
                    rhs: crate::graphql::Operand::from("tenant"),
                },
                "operator `HasKey`",
            ),
        ];
        for (predicate, expected) in invalid {
            let pool = sqlx::sqlite::SqlitePoolOptions::new()
                .connect_lazy("sqlite::memory:")
                .unwrap();
            let project = ReadModelCatalog::new("metrics-service").table_schema(metrics());
            let mut builder = GraphqlEngine::from_schema_catalog(&project, pool)
                .unwrap()
                .identity(crate::graphql::IdentityConfig::dev_headers())
                .roles(&["restricted"]);
            insert_permission(
                &mut builder,
                "MetricView",
                "restricted",
                read().all_columns().rows(predicate),
            );
            let error = builder
                .build()
                .err()
                .expect("mistyped row-policy literal must fail");
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}

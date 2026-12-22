//! Shared manifest and real CLI harness for client and package tests.
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

pub(super) const ROLE_MANIFEST: &str = r#"{
  "manifest_version": 2,
  "protocol_version": 1,
  "service_id": "todos",
  "surface": {
    "kind": "role",
    "name": "user"
  },
  "execution": {
    "max_depth": 8,
    "max_fields": 500,
    "max_rows": 200000,
    "max_bool_width": 256,
    "max_in_list": 1000
  },
  "capabilities": {
    "live_queries": false,
    "record_revisions": false,
    "tombstones": false,
    "causal_receipts": false,
    "live_resume": false,
    "query_fallback": "revalidate",
    "cache_scope": true,
    "confirmed_persistence": false
  },
  "scalar_codecs": [
    {
      "scalar": "BigInt",
      "codec": "json_number_precision_limited"
    },
    {
      "scalar": "Boolean",
      "codec": "boolean"
    },
    {
      "scalar": "Bytea",
      "codec": "base64"
    },
    {
      "scalar": "Float",
      "codec": "float64"
    },
    {
      "scalar": "ID",
      "codec": "string"
    },
    {
      "scalar": "Int",
      "codec": "int32"
    },
    {
      "scalar": "JSON",
      "codec": "json"
    },
    {
      "scalar": "String",
      "codec": "string"
    },
    {
      "scalar": "Timestamptz",
      "codec": "string_unvalidated_timestamp"
    }
  ],
  "models": [
    {
      "id": "Todo",
      "typename": "Todo",
      "source_table": "todos",
      "dependencies": [
        "todos"
      ],
      "normalization": {
        "kind": "normalized",
        "fields": [
          {
            "name": "id",
            "codec": "string"
          }
        ],
        "encoding": "canonical_json_tuple_v1"
      },
      "fields": [
        {
          "name": "id",
          "scalar": "ID",
          "codec": "string",
          "nullable": false
        },
        {
          "name": "title",
          "scalar": "String",
          "codec": "string",
          "nullable": false
        }
      ],
      "relationships": [],
      "filter_input": {
        "type_name": "todos_bool_exp",
        "fields": [
          {
            "name": "id",
            "operators": [
              "_eq",
              "_neq",
              "_gt",
              "_gte",
              "_lt",
              "_lte",
              "_in",
              "_nin",
              "_is_null"
            ]
          },
          {
            "name": "title",
            "operators": [
              "_eq",
              "_neq",
              "_gt",
              "_gte",
              "_lt",
              "_lte",
              "_in",
              "_nin",
              "_is_null",
              "_like",
              "_ilike"
            ]
          }
        ],
        "relationships": []
      },
      "row_policy": {
        "kind": "unrestricted"
      },
      "record_revisions": false,
      "tombstones": false
    }
  ],
  "roots": [
    {
      "id": "query:todos",
      "operation": "query",
      "name": "todos",
      "kind": "list",
      "model": "Todo",
      "arguments": [
        {
          "name": "where",
          "kind": "filter",
          "type_name": "todos_bool_exp",
          "nullable": true,
          "list": false
        },
        {
          "name": "order_by",
          "kind": "order",
          "type_name": "todos_order_by",
          "nullable": true,
          "list": true
        },
        {
          "name": "limit",
          "kind": "limit",
          "type_name": "Int",
          "nullable": true,
          "list": false,
          "codec": "int32"
        },
        {
          "name": "offset",
          "kind": "offset",
          "type_name": "Int",
          "nullable": true,
          "list": false,
          "codec": "int32"
        }
      ],
      "filter": {
        "fields": [
          {
            "name": "id",
            "operators": [
              "_eq",
              "_neq",
              "_gt",
              "_gte",
              "_lt",
              "_lte",
              "_in",
              "_nin",
              "_is_null"
            ]
          },
          {
            "name": "title",
            "operators": [
              "_eq",
              "_neq",
              "_gt",
              "_gte",
              "_lt",
              "_lte",
              "_in",
              "_nin",
              "_is_null",
              "_like",
              "_ilike"
            ]
          }
        ],
        "relationships": [],
        "row_policy": {
          "kind": "unrestricted"
        }
      },
      "order": {
        "fields": [
          "id",
          "title"
        ],
        "values": [
          "asc",
          "asc_nulls_first",
          "asc_nulls_last",
          "desc",
          "desc_nulls_first",
          "desc_nulls_last"
        ]
      },
      "pagination": {
        "kind": "offset",
        "default_limit": 100,
        "max_limit": 1000,
        "coverage": "window"
      },
      "aggregate": null,
      "dependencies": [
        "todos"
      ],
      "live": false
    }
  ],
  "commands": [],
  "protocol_operations": {
    "version": 1,
    "command_status": null
  },
  "projectors": [],
  "projection_programs": [],
  "projection_bindings": []
}"#;

/// Stamp a test manifest with the crate's protocol fingerprint and the schema
/// fingerprint of its own content, as the exporter does, so an edited fixture
/// stays a valid export without pasting digests.
pub(super) fn sealed_manifest(json: &str) -> String {
    let mut value: serde_json::Value = serde_json::from_str(json).expect("test manifest is JSON");
    value["protocol_fingerprint"] = distributed::graphql::client_protocol_fingerprint()
        .expect("protocol fingerprint")
        .into();
    value["schema_fingerprint"] = "".into();
    let manifest: distributed::graphql::DistributedClientManifest =
        serde_json::from_value(value.clone()).expect("test manifest decodes");
    value["schema_fingerprint"] = manifest
        .computed_schema_fingerprint()
        .expect("test manifest is serializable")
        .into();
    serde_json::to_string_pretty(&value).expect("serialize test manifest")
}

pub(super) fn write_document(project: &Path, relative: &str, source: &str) {
    let path = project.join(relative);
    fs::create_dir_all(path.parent().expect("document has a parent"))
        .expect("create GraphQL document parent");
    fs::write(path, source).expect("write GraphQL document");
}

pub(super) fn distributed_client(project: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_distributed"))
        .arg("client")
        .args(args)
        .current_dir(project)
        .output()
        .expect("distributed should run")
}

pub(super) fn generate(project: &Path, documents: &str, extra: &[&str]) -> Output {
    let mut args = vec![
        "--manifest",
        "client-manifest.json",
        "--role",
        "user",
        "--documents",
        documents,
        "--out",
        "generated",
    ];
    args.extend_from_slice(extra);
    distributed_client(project, &args)
}

pub(super) fn snapshot_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, directory: &Path, snapshot: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries = fs::read_dir(directory)
            .unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
            .map(|entry| entry.expect("read directory entry"))
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let file_type = entry.file_type().expect("read entry type");
            if file_type.is_dir() {
                visit(root, &path, snapshot);
            } else if file_type.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .expect("snapshot path remains below root")
                    .to_string_lossy()
                    .replace('\\', "/");
                snapshot.insert(relative, fs::read(&path).expect("read snapshot file"));
            } else {
                panic!("unexpected entry in test snapshot: {}", path.display());
            }
        }
    }

    let mut snapshot = BTreeMap::new();
    visit(root, root, &mut snapshot);
    snapshot
}

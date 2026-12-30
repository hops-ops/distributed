#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlDialect {
    #[cfg_attr(not(feature = "postgres"), allow(dead_code))]
    Postgres,
    Sqlite,
}

/// Dialect-specific SQL fragment table (dedup-4).
///
/// Prefer `dialect.ops()` over ad-hoc match arms for JSON aggregate / object /
/// empty-array strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialectOps {
    pub json_agg: &'static str,
    pub empty_array: &'static str,
    pub build_object: &'static str,
    pub build_array: &'static str,
    /// SQLite wraps list roots with `json(...)`; Postgres leaves this empty.
    pub json_cast_fn: Option<&'static str>,
    /// Names the column of [`elements`](Self::elements) `value`.
    pub(super) element_column: &'static str,
    /// The type integer columns compare as.
    pub(super) integer: &'static str,
}

impl SqlDialect {
    pub fn ops(self) -> DialectOps {
        match self {
            SqlDialect::Postgres => DialectOps {
                json_agg: "jsonb_agg",
                empty_array: "'[]'::jsonb",
                build_object: "jsonb_build_object",
                build_array: "jsonb_build_array",
                json_cast_fn: None,
                element_column: "(value)",
                integer: "BIGINT",
            },
            SqlDialect::Sqlite => DialectOps {
                json_agg: "json_group_array",
                empty_array: "'[]'",
                build_object: "json_object",
                build_array: "json_array",
                // Ensures json_object TEXT is treated as JSON, not a JSON string.
                json_cast_fn: Some("json"),
                element_column: "",
                integer: "INTEGER",
            },
        }
    }
}

impl DialectOps {
    /// A JSON-valued subquery embedded as a member of an enclosing object.
    ///
    /// SQLite marks JSON with a value subtype that a scalar subquery does not
    /// reliably carry out (it depends on the SQLite version and on how the
    /// subquery is evaluated). Without the subtype the enclosing
    /// `json_object` stores the nested JSON as a string. `json()` restores
    /// it, and maps SQL NULL to NULL, so an absent row stays `null`.
    pub(super) fn nested_json(&self, subquery: String) -> String {
        match self.json_cast_fn {
            None => subquery,
            Some(cast) => format!("{cast}({subquery})"),
        }
    }

    /// The elements of the list at `path` in a `json` value, as rows. A path
    /// is member names, dot-separated; there are none at one that leads
    /// nowhere.
    pub(super) fn elements(&self, json: &str, path: &str) -> String {
        match self.json_cast_fn {
            None => format!("jsonb_array_elements({json} #> '{}')", array_path(path)),
            Some(_) => format!("json_each({json}, '{}')", member_path(path)),
        }
    }

    /// The scalar at `path` in a `json` value, as text.
    pub(super) fn text_at(&self, json: &str, path: &str) -> String {
        match self.json_cast_fn {
            None => format!("({json} #>> '{}')", array_path(path)),
            Some(_) => format!("json_extract({json}, '{}')", member_path(path)),
        }
    }
}

/// A path as Postgres spells it: `{a,b}`.
fn array_path(path: &str) -> String {
    format!("{{{}}}", path.replace('.', ","))
}

/// A path as SQLite spells it: `$."a"."b"`.
fn member_path(path: &str) -> String {
    let members = path.split('.').filter(|member| !member.is_empty());
    let members: String = members.map(|member| format!(".\"{member}\"")).collect();
    format!("${members}")
}

/// `column` matched against a text `pattern`, with one meaning on both
/// dialects:
///
/// - `%` matches any run of characters and `_` exactly one;
/// - `escape` makes the character after it literal, and may not end the pattern;
/// - `case_sensitive` compares characters exactly; otherwise ASCII letters
///   fold and every other character still compares exactly.
///
/// Returns the predicate and the value to bind at `placeholder`.
///
/// The dialects' own operators disagree, which is why none is used bare:
/// SQLite `LIKE` folds ASCII and has no default escape, Postgres `LIKE` is
/// exact with `\` as its default escape, and Postgres `ILIKE` folds by the
/// column's collation. So the case-sensitive form is `GLOB` on SQLite, with
/// the pattern translated, and the folding form relies on generated Postgres
/// text columns being `COLLATE "C"`, under which `ILIKE` folds ASCII only.
pub(super) fn text_pattern(
    dialect: SqlDialect,
    column: &str,
    placeholder: &str,
    pattern: &str,
    escape: char,
    case_sensitive: bool,
) -> Result<(String, String), String> {
    let mut glob = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        let literal = if ch == escape {
            chars
                .next()
                .ok_or("a pattern must not end with its escape character")?
        } else if ch == '%' {
            glob.push('*');
            continue;
        } else if ch == '_' {
            glob.push('?');
            continue;
        } else {
            ch
        };
        match literal {
            '*' | '?' | '[' => {
                glob.push('[');
                glob.push(literal);
                glob.push(']');
            }
            other => glob.push(other),
        }
    }
    Ok(match (dialect, case_sensitive) {
        (SqlDialect::Sqlite, true) => (format!("{column} GLOB {placeholder}"), glob),
        (SqlDialect::Sqlite, false) | (SqlDialect::Postgres, true) => (
            format!("{column} LIKE {placeholder} ESCAPE '{escape}'"),
            pattern.to_string(),
        ),
        (SqlDialect::Postgres, false) => (
            format!("{column} ILIKE {placeholder} ESCAPE '{escape}'"),
            pattern.to_string(),
        ),
    })
}

pub(super) fn placeholder(dialect: SqlDialect, n: usize) -> String {
    match dialect {
        SqlDialect::Postgres => format!("${n}"),
        SqlDialect::Sqlite => "?".into(),
    }
}

#[cfg(test)]
mod dialect_ops_tests {
    use super::*;

    #[test]
    fn postgres_ops_table() {
        let ops = SqlDialect::Postgres.ops();
        assert_eq!(ops.json_agg, "jsonb_agg");
        assert_eq!(ops.empty_array, "'[]'::jsonb");
        assert_eq!(ops.build_object, "jsonb_build_object");
        assert_eq!(ops.json_cast_fn, None);
        assert_eq!(placeholder(SqlDialect::Postgres, 3), "$3");
    }

    #[test]
    fn sqlite_ops_table() {
        let ops = SqlDialect::Sqlite.ops();
        assert_eq!(ops.json_agg, "json_group_array");
        assert_eq!(ops.empty_array, "'[]'");
        assert_eq!(ops.build_object, "json_object");
        assert_eq!(ops.json_cast_fn, Some("json"));
        assert_eq!(placeholder(SqlDialect::Sqlite, 1), "?");
    }

    #[test]
    fn case_sensitive_sqlite_patterns_become_glob() {
        let glob = |pattern| {
            text_pattern(SqlDialect::Sqlite, "c", "?", pattern, '\\', true)
                .unwrap()
                .1
        };
        assert_eq!(glob("a%b_c"), "a*b?c");
        assert_eq!(glob(r"100\%"), "100%");
        assert_eq!(glob(r"a\_b"), "a_b");
        assert_eq!(glob("a*b?c[d]"), "a[*]b[?]c[[]d]");
        assert_eq!(glob(r"a\\b"), r"a\b");
        assert!(text_pattern(SqlDialect::Sqlite, "c", "?", r"a\", '\\', true).is_err());
        assert!(text_pattern(SqlDialect::Postgres, "c", "$1", r"a\", '\\', false).is_err());
    }
}

//! Include / exclude matching for command and event names.

/// Whether `name` should be captured.
///
/// Exclude wins. An include list, when present, requires a match. A pattern
/// ending in `*` is a prefix match; otherwise the match is exact.
pub(super) fn allowed(name: &str, include: Option<&[String]>, exclude: &[String]) -> bool {
    if exclude.iter().any(|pattern| matches_pattern(name, pattern)) {
        return false;
    }
    match include {
        Some(include) => include.iter().any(|pattern| matches_pattern(name, pattern)),
        None => true,
    }
}

fn matches_pattern(name: &str, pattern: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('*') {
        name.starts_with(prefix)
    } else {
        name == pattern
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclude_wins_over_include() {
        let include = vec!["todo.*".into()];
        let exclude = vec!["todo.health".into()];
        assert!(allowed("todo.create", Some(&include), &exclude));
        assert!(!allowed("todo.health", Some(&include), &exclude));
        assert!(!allowed("order.create", Some(&include), &exclude));
    }

    #[test]
    fn missing_include_admits_every_name_except_excluded() {
        let exclude = vec!["internal.*".into()];
        assert!(allowed("todo.create", None, &exclude));
        assert!(!allowed("internal.gc", None, &exclude));
    }
}

//! Common validation for identifiers and bounded text.

/// Maximum length of an ASCII identifier.
pub const ID_MAX: usize = 64;

/// Trim `value` and reject empty or over-long identifiers.
pub fn require_id(field: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > ID_MAX {
        return Err(format!("{field} must be 1..={ID_MAX} characters"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
    {
        return Err(format!(
            "{field} may contain only ASCII letters, digits, '-', '_', '.', ':'"
        ));
    }
    Ok(trimmed.to_string())
}

/// Free-form text clipped to `max` characters after trim.
pub fn clip_text(value: &str, max: usize) -> String {
    value.trim().chars().take(max).collect()
}

/// Required non-empty text of at most `max` characters.
pub fn require_text(field: &str, value: &str, max: usize) -> Result<String, String> {
    let trimmed = value.trim();
    let len = trimmed.chars().count();
    if len == 0 || len > max {
        return Err(format!("{field} must be 1..={max} characters"));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrain_identifiers_and_count_text_as_characters() {
        assert_eq!(require_id("id", "  a:b-1 ").unwrap(), "a:b-1");
        for id in ["", "a/b", &"x".repeat(ID_MAX + 1)] {
            assert!(require_id("id", id).is_err());
        }
        assert_eq!(
            require_text("name", " こんにちは ", 5).unwrap(),
            "こんにちは"
        );
        assert!(require_text("name", "こんにちは", 4).is_err());
        assert_eq!(clip_text(" こんにちは ", 2), "こん");
    }
}

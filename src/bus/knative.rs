//! Knative manifest helpers: sanitize Kubernetes names for the `Trigger`s
//! [`KnativeBus::manifests`](super::KnativeBus::manifests) renders.
//!
//! The CloudEvents HTTP *ingress* (the consume side) is `Service`-coupled and
//! lives on the microsvc side (`microsvc::cloud_events_router`); this module keeps
//! only the manifest helpers [`KnativeBus`](super::KnativeBus) uses.
//!
//! Requires the `http` feature.

use std::collections::HashSet;

/// Sanitize a string into an RFC 1123 DNS label usable as a Kubernetes resource
/// name: lowercase, ASCII-alphanumeric or `-`, no leading/trailing `-`, ≤63
/// chars. Used for generated `Trigger` names, whose CloudEvent-type segment can
/// contain dots/uppercase/other characters that are invalid in k8s names.
pub(super) fn sanitize_k8s_name(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|c| {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_alphanumeric() {
                c
            } else {
                '-'
            }
        })
        .collect();
    let capped: String = mapped.trim_matches('-').chars().take(63).collect();
    let trimmed = capped.trim_end_matches('-');
    if trimmed.is_empty() {
        "x".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Sanitize `raw` into a Kubernetes name that is **unique** within `used`.
///
/// Distinct CloudEvent types can normalize to the same DNS label (e.g.
/// `order.created` and `order-created`, or a command and an event of the same
/// name) — which would otherwise emit two `Trigger`s with the same
/// `metadata.name`, the second silently clobbering the first on apply. On a
/// collision, append a numeric suffix, truncating the base so the result stays
/// within the 63-char label limit. The Trigger's `type:` filter still carries the
/// raw event name, so routing is unaffected; only the resource name is adjusted.
pub(super) fn unique_k8s_name(raw: &str, used: &mut HashSet<String>) -> String {
    let base = sanitize_k8s_name(raw);
    if used.insert(base.clone()) {
        return base;
    }
    let mut n = 2usize;
    loop {
        let suffix = format!("-{n}");
        let head = base.len().min(63usize.saturating_sub(suffix.len()));
        let candidate = format!("{}{suffix}", base[..head].trim_end_matches('-'));
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_k8s_name_enforces_rfc1123() {
        // Valid names pass through unchanged.
        assert_eq!(
            sanitize_k8s_name("checkout-projection-seat-reserved"),
            "checkout-projection-seat-reserved"
        );
        // Dots, uppercase, and other characters become '-' and lowercase.
        assert_eq!(sanitize_k8s_name("Order.Created!"), "order-created");
        // No leading/trailing dashes, capped at 63 chars.
        let long = "a".repeat(80);
        let out = sanitize_k8s_name(&format!(".{long}."));
        assert_eq!(out.len(), 63);
        assert!(!out.starts_with('-') && !out.ends_with('-'));
        // All-invalid degrades to a safe placeholder.
        assert_eq!(sanitize_k8s_name("..."), "x");
    }

    #[test]
    fn unique_k8s_name_caps_suffixed_names_at_63_chars() {
        let mut used = HashSet::new();
        let long = "a".repeat(80);
        let first = unique_k8s_name(&long, &mut used);
        let second = unique_k8s_name(&long, &mut used);
        assert_eq!(first.len(), 63);
        assert_ne!(first, second);
        assert!(second.len() <= 63);
        assert!(second.ends_with("-2"));
    }
}

//! Read entitlements asserted by the authenticated host.

/// Comma-separated entitlements supplied by the trusted gateway.
pub const ENTITLEMENTS_CLAIM: &str = "x-entitlements";

/// Entitlements asserted on the verified session.
pub fn session_entitlements(session: &distributed::microsvc::Session) -> Vec<String> {
    session
        .get(ENTITLEMENTS_CLAIM)
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed::microsvc::Session;

    #[test]
    fn absent_claim_grants_nothing() {
        let mut session = Session::new();
        assert!(session_entitlements(&session).is_empty());
        session.set(ENTITLEMENTS_CLAIM, " reader, , writer ");
        assert_eq!(session_entitlements(&session), ["reader", "writer"]);
    }
}

//! Short-lived HMAC-SHA256 [`JoinTicket`]s for an allocated match server.
//!
//! Compact form: `base64url(claims JSON) "." base64url(HMAC-SHA256(key,
//! payload))`. Verification rejects a bad signature, an expired ticket, a
//! mismatched [`MatchId`](super::MatchId), or a stale `generation`.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use super::allocator::AllocatedEndpoint;
use super::instance::MatchId;

type HmacSha256 = Hmac<Sha256>;

/// Claims bound into a [`JoinTicket`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinTicketClaims {
    /// Match the ticket admits to.
    pub match_id: MatchId,
    /// Player principal.
    pub player_id: String,
    /// Play session.
    pub play_session_id: String,
    /// Server the client should connect to.
    pub endpoint: AllocatedEndpoint,
    /// Server generation. Failover increments this so old tickets die.
    pub generation: u64,
    /// Issue time (Unix ms).
    pub issued_at_ms: u64,
    /// Expiry (Unix ms).
    pub expires_at_ms: u64,
}

/// Why a [`JoinTicket`] was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinTicketError {
    /// Not `payload.signature` of JSON claims.
    Malformed,
    /// HMAC mismatch.
    BadSignature,
    /// `expires_at_ms` is not after `now_ms`.
    Expired,
    /// Ticket is for another match.
    MismatchedMatch {
        /// Match the verifier expected.
        expected: MatchId,
        /// Match in the ticket.
        got: MatchId,
    },
    /// Ticket generation is not the live server generation.
    StaleGeneration {
        /// Live generation.
        expected: u64,
        /// Generation in the ticket.
        got: u64,
    },
}

impl std::fmt::Display for JoinTicketError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed => f.write_str("malformed join ticket"),
            Self::BadSignature => f.write_str("join ticket signature mismatch"),
            Self::Expired => f.write_str("join ticket expired"),
            Self::MismatchedMatch { expected, got } => {
                write!(f, "join ticket match {got} != {expected}")
            }
            Self::StaleGeneration { expected, got } => {
                write!(f, "join ticket generation {got} != live {expected}")
            }
        }
    }
}

impl std::error::Error for JoinTicketError {}

/// Signed join ticket (compact encoding).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinTicket {
    token: String,
}

impl JoinTicket {
    /// Wrap an already-encoded token.
    pub fn from_token(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
        }
    }

    /// Compact encoding presented by the client.
    pub fn as_str(&self) -> &str {
        &self.token
    }
}

/// Shared HMAC key for match join tickets.
#[derive(Clone)]
pub struct JoinTicketKey {
    secret: Vec<u8>,
}

impl std::fmt::Debug for JoinTicketKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JoinTicketKey([redacted])")
    }
}

impl JoinTicketKey {
    /// Key from secret bytes.
    pub fn new(secret: impl Into<Vec<u8>>) -> Self {
        Self {
            secret: secret.into(),
        }
    }

    fn mac(&self) -> HmacSha256 {
        HmacSha256::new_from_slice(&self.secret).expect("HMAC accepts any key length")
    }

    /// Sign `claims`.
    pub fn sign(&self, claims: &JoinTicketClaims) -> JoinTicket {
        let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).expect("claims serialize"));
        let mut mac = self.mac();
        mac.update(payload.as_bytes());
        let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        JoinTicket {
            token: format!("{payload}.{sig}"),
        }
    }

    /// Verify signature, expiry, match id and generation.
    pub fn verify(
        &self,
        ticket: &str,
        expected_match: &MatchId,
        expected_generation: u64,
        now_ms: u64,
    ) -> Result<JoinTicketClaims, JoinTicketError> {
        let claims = self.decode(ticket)?;
        if claims.expires_at_ms <= now_ms {
            return Err(JoinTicketError::Expired);
        }
        if &claims.match_id != expected_match {
            return Err(JoinTicketError::MismatchedMatch {
                expected: expected_match.clone(),
                got: claims.match_id,
            });
        }
        if claims.generation != expected_generation {
            return Err(JoinTicketError::StaleGeneration {
                expected: expected_generation,
                got: claims.generation,
            });
        }
        Ok(claims)
    }

    /// Signature check only.
    pub fn decode(&self, ticket: &str) -> Result<JoinTicketClaims, JoinTicketError> {
        let mut parts = ticket.split('.');
        let (Some(payload), Some(sig), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(JoinTicketError::Malformed);
        };
        let sig = URL_SAFE_NO_PAD
            .decode(sig)
            .map_err(|_| JoinTicketError::Malformed)?;
        let mut mac = self.mac();
        mac.update(payload.as_bytes());
        mac.verify_slice(&sig)
            .map_err(|_| JoinTicketError::BadSignature)?;
        let bytes = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| JoinTicketError::Malformed)?;
        serde_json::from_slice(&bytes).map_err(|_| JoinTicketError::Malformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::match_handoff::{AllocatedEndpoint, FleetTier};

    fn endpoint() -> AllocatedEndpoint {
        AllocatedEndpoint {
            allocation_id: "alloc-1".into(),
            host: "127.0.0.1".into(),
            port: 7000,
            protocol: "udp".into(),
            region: "local".into(),
            fleet_tier: FleetTier::SpotStandard,
        }
    }

    fn claims() -> JoinTicketClaims {
        JoinTicketClaims {
            match_id: MatchId::new("m-1"),
            player_id: "alice".into(),
            play_session_id: "s-alice".into(),
            endpoint: endpoint(),
            generation: 1,
            issued_at_ms: 1_000,
            expires_at_ms: 5_000,
        }
    }

    #[test]
    fn signs_and_verifies() {
        let key = JoinTicketKey::new("secret");
        let ticket = key.sign(&claims());
        let verified = key
            .verify(ticket.as_str(), &MatchId::new("m-1"), 1, 2_000)
            .unwrap();
        assert_eq!(verified, claims());
    }

    #[test]
    fn rejects_bad_signature_expiry_match_and_stale_generation() {
        let key = JoinTicketKey::new("secret");
        let ticket = key.sign(&claims());
        assert_eq!(
            JoinTicketKey::new("other").verify(ticket.as_str(), &MatchId::new("m-1"), 1, 2_000),
            Err(JoinTicketError::BadSignature)
        );
        assert_eq!(
            key.verify(ticket.as_str(), &MatchId::new("m-1"), 1, 5_000),
            Err(JoinTicketError::Expired)
        );
        assert!(matches!(
            key.verify(ticket.as_str(), &MatchId::new("m-2"), 1, 2_000),
            Err(JoinTicketError::MismatchedMatch { .. })
        ));
        assert_eq!(
            key.verify(ticket.as_str(), &MatchId::new("m-1"), 2, 2_000),
            Err(JoinTicketError::StaleGeneration {
                expected: 2,
                got: 1
            })
        );
        assert_eq!(
            key.verify("not-a-ticket", &MatchId::new("m-1"), 1, 2_000),
            Err(JoinTicketError::Malformed)
        );
    }
}

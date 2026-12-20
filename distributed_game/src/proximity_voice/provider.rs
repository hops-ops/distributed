//! Pluggable voice-room providers: mint join tokens and apply subscription
//! deltas. Network I/O stays out of this crate; LiveKit support builds the
//! HS256 JWT and the `UpdateSubscriptions` payloads a host then POSTs.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::router::VoiceSubscriptionDelta;

/// Why a provider refused a token or a subscription sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceProviderError {
    /// Room or identity was empty.
    InvalidRequest(&'static str),
    /// API key / secret missing.
    MissingCredentials,
    /// Token TTL was zero.
    InvalidTtl,
    /// The in-memory room has no such listener.
    UnknownListener(String),
}

impl std::fmt::Display for VoiceProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRequest(what) => write!(f, "invalid voice request: {what}"),
            Self::MissingCredentials => f.write_str("voice provider credentials are missing"),
            Self::InvalidTtl => f.write_str("voice token ttl must be greater than 0"),
            Self::UnknownListener(id) => write!(f, "unknown voice listener `{id}`"),
        }
    }
}

impl std::error::Error for VoiceProviderError {}

/// Token mint request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceTokenRequest {
    /// SFU room id.
    pub room_id: String,
    /// Participant identity (player id).
    pub identity: String,
    /// Display name, if any.
    pub name: Option<String>,
    /// May publish a microphone track.
    pub can_publish: bool,
    /// May subscribe to other tracks.
    pub can_subscribe: bool,
    /// Token lifetime in seconds.
    pub ttl_secs: u64,
    /// Unix seconds used as `nbf` / issued-at. Tests pin this.
    pub now_unix: u64,
}

/// Minted join token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRoomToken {
    /// Compact JWT or provider-specific token.
    pub token: String,
    /// Room the token admits.
    pub room_id: String,
    /// Identity the token names.
    pub identity: String,
    /// Expiry, Unix seconds.
    pub expires_at: u64,
}

/// One SFU track-subscription change the host still has to deliver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceTrackUpdate {
    /// Room the update belongs to.
    pub room_id: String,
    /// Listener whose subscriptions change.
    pub listener_id: String,
    /// Track ids (speaker ids until the SFU reports SIDs).
    pub track_ids: Vec<String>,
    /// `true` = subscribe, `false` = unsubscribe.
    pub subscribe: bool,
}

/// Result of [`VoiceRoomProvider::sync_subscriptions`].
///
/// [`Applied`](Self::Applied) means the provider itself updated the room.
/// [`Pending`](Self::Pending) means the SFU is unchanged until the host
/// delivers `updates`. Callers must not treat `Pending` as applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceSubscriptionSync {
    /// The provider applied the delta (in-memory / local).
    Applied,
    /// Host must deliver these updates; the remote room has not changed.
    Pending {
        /// Payloads to POST (or otherwise send) to the SFU.
        updates: Vec<VoiceTrackUpdate>,
    },
}

impl VoiceSubscriptionSync {
    /// True only when the provider applied the delta itself.
    pub fn is_applied(&self) -> bool {
        matches!(self, Self::Applied)
    }
}

/// Mint tokens and sync per-listener subscription deltas.
pub trait VoiceRoomProvider {
    /// Mint a join token for `request`.
    fn mint_token(&self, request: VoiceTokenRequest) -> Result<VoiceRoomToken, VoiceProviderError>;

    /// Sync `delta` for `listener_id` in `room_id`.
    ///
    /// Returns [`VoiceSubscriptionSync::Applied`] only when this provider
    /// updated the room. A no-sockets adapter returns
    /// [`VoiceSubscriptionSync::Pending`] with the payloads the host must
    /// deliver; that is not success of the SFU update.
    fn sync_subscriptions(
        &self,
        room_id: &str,
        listener_id: &str,
        delta: &VoiceSubscriptionDelta,
    ) -> Result<VoiceSubscriptionSync, VoiceProviderError>;
}

/// Deterministic in-process provider for unit tests and local dev.
#[derive(Debug, Default)]
pub struct InMemoryVoiceProvider {
    inner: Mutex<MemoryState>,
}

#[derive(Debug, Default)]
struct MemoryState {
    tokens: Vec<VoiceRoomToken>,
    /// room -> listener -> subscribed speaker ids
    subscriptions: HashMap<String, HashMap<String, Vec<String>>>,
}

impl InMemoryVoiceProvider {
    /// Empty provider.
    pub fn new() -> Self {
        Self::default()
    }

    /// Tokens minted so far, in mint order.
    pub fn minted_tokens(&self) -> Vec<VoiceRoomToken> {
        self.inner
            .lock()
            .expect("in-memory voice provider lock")
            .tokens
            .clone()
    }

    /// Speakers `listener_id` is subscribed to in `room_id`.
    pub fn subscriptions(&self, room_id: &str, listener_id: &str) -> Vec<String> {
        self.inner
            .lock()
            .expect("in-memory voice provider lock")
            .subscriptions
            .get(room_id)
            .and_then(|room| room.get(listener_id))
            .cloned()
            .unwrap_or_default()
    }
}

impl VoiceRoomProvider for InMemoryVoiceProvider {
    fn mint_token(&self, request: VoiceTokenRequest) -> Result<VoiceRoomToken, VoiceProviderError> {
        validate_request(&request)?;
        let token = VoiceRoomToken {
            token: format!(
                "mem.{}.{}.{}",
                request.room_id, request.identity, request.ttl_secs
            ),
            room_id: request.room_id,
            identity: request.identity,
            expires_at: request.now_unix.saturating_add(request.ttl_secs),
        };
        self.inner
            .lock()
            .expect("in-memory voice provider lock")
            .tokens
            .push(token.clone());
        Ok(token)
    }

    fn sync_subscriptions(
        &self,
        room_id: &str,
        listener_id: &str,
        delta: &VoiceSubscriptionDelta,
    ) -> Result<VoiceSubscriptionSync, VoiceProviderError> {
        if room_id.is_empty() {
            return Err(VoiceProviderError::InvalidRequest("room_id"));
        }
        if listener_id.is_empty() {
            return Err(VoiceProviderError::InvalidRequest("listener_id"));
        }
        let mut state = self.inner.lock().expect("in-memory voice provider lock");
        let room = state.subscriptions.entry(room_id.to_string()).or_default();
        let tracks = room.entry(listener_id.to_string()).or_default();
        tracks.retain(|id| !delta.unsubscribe.iter().any(|drop| drop == id));
        for speaker in delta.subscribe.iter().chain(delta.update.iter()) {
            if !tracks.iter().any(|id| id == &speaker.speaker_id) {
                tracks.push(speaker.speaker_id.clone());
            }
        }
        tracks.sort();
        Ok(VoiceSubscriptionSync::Applied)
    }
}

fn validate_request(request: &VoiceTokenRequest) -> Result<(), VoiceProviderError> {
    if request.room_id.is_empty() {
        return Err(VoiceProviderError::InvalidRequest("room_id"));
    }
    if request.identity.is_empty() {
        return Err(VoiceProviderError::InvalidRequest("identity"));
    }
    if request.ttl_secs == 0 {
        return Err(VoiceProviderError::InvalidTtl);
    }
    Ok(())
}

/// LiveKit `UpdateSubscriptions` JSON body (Twirp / proto3 JSON).
#[cfg(feature = "voice")]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveKitSubscriptionUpdate {
    /// Room name.
    pub room: String,
    /// Listener identity.
    pub identity: String,
    /// Track SIDs to change. Hosts that key tracks by speaker id may put
    /// speaker ids here until the SFU reports SIDs.
    #[serde(rename = "trackSids")]
    pub track_sids: Vec<String>,
    /// `true` = subscribe, `false` = unsubscribe.
    pub subscribe: bool,
}

/// LiveKit access-token minter (HS256) and subscription-payload builder.
///
/// Does not open sockets: the host POSTs [`LiveKitVoiceProvider::subscription_updates`]
/// to `/twirp/livekit.RoomService/UpdateSubscriptions`.
#[cfg(feature = "voice")]
#[derive(Clone)]
pub struct LiveKitVoiceProvider {
    api_key: String,
    api_secret: Vec<u8>,
}

#[cfg(feature = "voice")]
impl std::fmt::Debug for LiveKitVoiceProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveKitVoiceProvider")
            .field("api_key", &self.api_key)
            .field("api_secret", &"[redacted]")
            .finish()
    }
}

#[cfg(feature = "voice")]
impl LiveKitVoiceProvider {
    /// Provider for `api_key` / `api_secret`.
    pub fn new(
        api_key: impl Into<String>,
        api_secret: impl Into<Vec<u8>>,
    ) -> Result<Self, VoiceProviderError> {
        let api_key = api_key.into();
        let api_secret = api_secret.into();
        if api_key.is_empty() || api_secret.is_empty() {
            return Err(VoiceProviderError::MissingCredentials);
        }
        Ok(Self {
            api_key,
            api_secret,
        })
    }

    /// Build the LiveKit `UpdateSubscriptions` payloads for `delta`.
    /// Subscribe and update share one subscribe=true payload; removals are
    /// a second subscribe=false payload. Empty sides are omitted.
    pub fn subscription_updates(
        room_id: &str,
        listener_id: &str,
        delta: &VoiceSubscriptionDelta,
    ) -> Vec<LiveKitSubscriptionUpdate> {
        let mut out = Vec::new();
        let mut add: Vec<String> = delta
            .subscribe
            .iter()
            .chain(delta.update.iter())
            .map(|s| s.speaker_id.clone())
            .collect();
        add.sort();
        add.dedup();
        if !add.is_empty() {
            out.push(LiveKitSubscriptionUpdate {
                room: room_id.to_string(),
                identity: listener_id.to_string(),
                track_sids: add,
                subscribe: true,
            });
        }
        if !delta.unsubscribe.is_empty() {
            let mut drop = delta.unsubscribe.clone();
            drop.sort();
            out.push(LiveKitSubscriptionUpdate {
                room: room_id.to_string(),
                identity: listener_id.to_string(),
                track_sids: drop,
                subscribe: false,
            });
        }
        out
    }

    /// Same payloads as [`subscription_updates`](Self::subscription_updates),
    /// as provider-agnostic [`VoiceTrackUpdate`]s.
    pub fn track_updates(
        room_id: &str,
        listener_id: &str,
        delta: &VoiceSubscriptionDelta,
    ) -> Vec<VoiceTrackUpdate> {
        Self::subscription_updates(room_id, listener_id, delta)
            .into_iter()
            .map(|update| VoiceTrackUpdate {
                room_id: update.room,
                listener_id: update.identity,
                track_ids: update.track_sids,
                subscribe: update.subscribe,
            })
            .collect()
    }

    /// Verify an HS256 LiveKit token and return its claims. Used by tests
    /// and by hosts that want to inspect a mint.
    pub fn verify_token(
        &self,
        token: &str,
        now_unix: u64,
    ) -> Result<serde_json::Value, VoiceProviderError> {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        use hmac::{Hmac, Mac};
        use sha2::Sha256;

        let mut parts = token.split('.');
        let (Some(header), Some(payload), Some(sig), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(VoiceProviderError::InvalidRequest("malformed token"));
        };
        let signing_input = format!("{header}.{payload}");
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.api_secret).expect("HMAC accepts any key length");
        mac.update(signing_input.as_bytes());
        let expected = mac.finalize().into_bytes();
        let got = URL_SAFE_NO_PAD
            .decode(sig)
            .map_err(|_| VoiceProviderError::InvalidRequest("malformed token"))?;
        if got.as_slice() != expected.as_slice() {
            return Err(VoiceProviderError::InvalidRequest("bad signature"));
        }
        let header_json: serde_json::Value = serde_json::from_slice(
            &URL_SAFE_NO_PAD
                .decode(header)
                .map_err(|_| VoiceProviderError::InvalidRequest("malformed token"))?,
        )
        .map_err(|_| VoiceProviderError::InvalidRequest("malformed token"))?;
        if header_json.get("alg").and_then(|v| v.as_str()) != Some("HS256") {
            return Err(VoiceProviderError::InvalidRequest("alg"));
        }
        let claims: serde_json::Value = serde_json::from_slice(
            &URL_SAFE_NO_PAD
                .decode(payload)
                .map_err(|_| VoiceProviderError::InvalidRequest("malformed token"))?,
        )
        .map_err(|_| VoiceProviderError::InvalidRequest("malformed token"))?;
        if let Some(exp) = claims.get("exp").and_then(|v| v.as_u64()) {
            if now_unix >= exp {
                return Err(VoiceProviderError::InvalidRequest("expired"));
            }
        }
        Ok(claims)
    }

    fn sign(&self, claims: &serde_json::Value) -> String {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        use hmac::{Hmac, Mac};
        use sha2::Sha256;

        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signing_input = format!("{header}.{payload}");
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.api_secret).expect("HMAC accepts any key length");
        mac.update(signing_input.as_bytes());
        let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        format!("{signing_input}.{sig}")
    }
}

#[cfg(feature = "voice")]
impl VoiceRoomProvider for LiveKitVoiceProvider {
    fn mint_token(&self, request: VoiceTokenRequest) -> Result<VoiceRoomToken, VoiceProviderError> {
        validate_request(&request)?;
        let exp = request.now_unix.saturating_add(request.ttl_secs);
        let mut claims = serde_json::json!({
            "iss": self.api_key,
            "sub": request.identity,
            "nbf": request.now_unix,
            "exp": exp,
            "video": {
                "roomJoin": true,
                "room": request.room_id,
                "canPublish": request.can_publish,
                "canSubscribe": request.can_subscribe,
            }
        });
        if let Some(name) = &request.name {
            claims["name"] = serde_json::Value::String(name.clone());
        }
        Ok(VoiceRoomToken {
            token: self.sign(&claims),
            room_id: request.room_id,
            identity: request.identity,
            expires_at: exp,
        })
    }

    fn sync_subscriptions(
        &self,
        room_id: &str,
        listener_id: &str,
        delta: &VoiceSubscriptionDelta,
    ) -> Result<VoiceSubscriptionSync, VoiceProviderError> {
        if room_id.is_empty() {
            return Err(VoiceProviderError::InvalidRequest("room_id"));
        }
        if listener_id.is_empty() {
            return Err(VoiceProviderError::InvalidRequest("listener_id"));
        }
        // No sockets: the host must POST these before the SFU changes.
        Ok(VoiceSubscriptionSync::Pending {
            updates: Self::track_updates(room_id, listener_id, delta),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proximity_voice::{AudibleSpeaker, HearVia, OcclusionHint};

    fn request() -> VoiceTokenRequest {
        VoiceTokenRequest {
            room_id: "chunk.0.0".into(),
            identity: "alice".into(),
            name: Some("Alice".into()),
            can_publish: true,
            can_subscribe: true,
            ttl_secs: 600,
            now_unix: 1_700_000_000,
        }
    }

    fn speaker(id: &str) -> AudibleSpeaker {
        AudibleSpeaker {
            speaker_id: id.into(),
            distance: 1.0,
            gain: 1.0,
            occlusion: OcclusionHint::None,
            hear_via: HearVia::Proximity,
        }
    }

    #[test]
    fn in_memory_provider_mints_deterministic_tokens() {
        let provider = InMemoryVoiceProvider::new();
        let token = provider.mint_token(request()).unwrap();
        assert_eq!(token.token, "mem.chunk.0.0.alice.600");
        assert_eq!(token.expires_at, 1_700_000_600);
        assert_eq!(provider.minted_tokens().len(), 1);
    }

    #[test]
    fn in_memory_provider_applies_subscription_deltas() {
        let provider = InMemoryVoiceProvider::new();
        assert_eq!(
            provider
                .sync_subscriptions(
                    "room",
                    "alice",
                    &VoiceSubscriptionDelta {
                        subscribe: vec![speaker("bob"), speaker("cara")],
                        unsubscribe: vec![],
                        update: vec![],
                    },
                )
                .unwrap(),
            VoiceSubscriptionSync::Applied
        );
        assert_eq!(provider.subscriptions("room", "alice"), vec!["bob", "cara"]);
        assert_eq!(
            provider
                .sync_subscriptions(
                    "room",
                    "alice",
                    &VoiceSubscriptionDelta {
                        subscribe: vec![speaker("dan")],
                        unsubscribe: vec!["cara".into()],
                        update: vec![speaker("bob")],
                    },
                )
                .unwrap(),
            VoiceSubscriptionSync::Applied
        );
        assert_eq!(provider.subscriptions("room", "alice"), vec!["bob", "dan"]);
    }

    #[test]
    fn in_memory_provider_rejects_empty_ids_and_zero_ttl() {
        let provider = InMemoryVoiceProvider::new();
        let mut bad = request();
        bad.room_id.clear();
        assert_eq!(
            provider.mint_token(bad).unwrap_err(),
            VoiceProviderError::InvalidRequest("room_id")
        );
        let mut bad = request();
        bad.ttl_secs = 0;
        assert_eq!(
            provider.mint_token(bad).unwrap_err(),
            VoiceProviderError::InvalidTtl
        );
    }

    #[cfg(feature = "voice")]
    #[test]
    fn livekit_jwt_has_hs256_video_grant_and_verifies() {
        let provider =
            LiveKitVoiceProvider::new("APIkey", b"secret-secret-secret-secret-12").unwrap();
        let token = provider.mint_token(request()).unwrap();
        let parts: Vec<_> = token.token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims = provider.verify_token(&token.token, 1_700_000_000).unwrap();
        assert_eq!(claims["iss"], "APIkey");
        assert_eq!(claims["sub"], "alice");
        assert_eq!(claims["name"], "Alice");
        assert_eq!(claims["video"]["roomJoin"], true);
        assert_eq!(claims["video"]["room"], "chunk.0.0");
        assert_eq!(claims["video"]["canPublish"], true);
        assert_eq!(claims["video"]["canSubscribe"], true);
        assert_eq!(claims["exp"], 1_700_000_600);
        assert!(provider.verify_token(&token.token, 1_700_000_600).is_err());
        let other = LiveKitVoiceProvider::new("APIkey", b"other-secret-other-secret-12").unwrap();
        assert!(other.verify_token(&token.token, 1_700_000_000).is_err());
    }

    #[cfg(feature = "voice")]
    #[test]
    fn livekit_subscription_payloads_split_subscribe_and_unsubscribe() {
        let delta = VoiceSubscriptionDelta {
            subscribe: vec![speaker("bob")],
            unsubscribe: vec!["cara".into()],
            update: vec![speaker("dan")],
        };
        let payloads = LiveKitVoiceProvider::subscription_updates("room", "alice", &delta);
        assert_eq!(payloads.len(), 2);
        assert!(payloads[0].subscribe);
        assert_eq!(payloads[0].track_sids, vec!["bob", "dan"]);
        assert!(!payloads[1].subscribe);
        assert_eq!(payloads[1].track_sids, vec!["cara"]);
        let json = serde_json::to_value(&payloads[0]).unwrap();
        assert_eq!(json["trackSids"][0], "bob");
        assert_eq!(json["identity"], "alice");
    }

    #[cfg(feature = "voice")]
    #[test]
    fn livekit_sync_subscriptions_returns_pending_updates_not_applied() {
        let provider =
            LiveKitVoiceProvider::new("APIkey", b"secret-secret-secret-secret-12").unwrap();
        let delta = VoiceSubscriptionDelta {
            subscribe: vec![speaker("bob")],
            unsubscribe: vec!["cara".into()],
            update: vec![],
        };
        let sync = provider
            .sync_subscriptions("room", "alice", &delta)
            .unwrap();
        assert!(!sync.is_applied());
        match sync {
            VoiceSubscriptionSync::Pending { updates } => {
                assert_eq!(updates.len(), 2);
                assert!(updates[0].subscribe);
                assert_eq!(updates[0].track_ids, vec!["bob"]);
                assert!(!updates[1].subscribe);
                assert_eq!(updates[1].track_ids, vec!["cara"]);
            }
            VoiceSubscriptionSync::Applied => panic!("LiveKit must not report Applied"),
        }
    }
}

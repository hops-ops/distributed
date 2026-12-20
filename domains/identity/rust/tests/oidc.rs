//! JWKS JWT verification and the explicit dev-mode bypass.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use distributed_identity::oidc::{OidcAuth, OidcToolkitConfig};
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use rsa::pkcs8::EncodePrivateKey;
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::json;

struct Keys {
    encoding: EncodingKey,
    jwks: String,
    kid: String,
}

fn mint_keys() -> Keys {
    let mut rng = rand::thread_rng();
    let private = RsaPrivateKey::new(&mut rng, 2048).expect("rsa");
    let public = RsaPublicKey::from(&private);
    let pem = private.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF).unwrap();
    let encoding = EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap();
    let kid = "toolkit-kid".to_string();
    let jwks = json!({
        "keys": [{
            "kty": "RSA",
            "kid": kid,
            "alg": "RS256",
            "use": "sig",
            "n": URL_SAFE_NO_PAD.encode(public.n().to_bytes_be()),
            "e": URL_SAFE_NO_PAD.encode(public.e().to_bytes_be()),
        }]
    })
    .to_string();
    Keys {
        encoding,
        jwks,
        kid,
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn token(keys: &Keys, claims: serde_json::Value) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(keys.kid.clone());
    encode(&header, &claims, &keys.encoding).unwrap()
}

#[test]
fn valid_jwks_token_extracts_sub_email_name_and_roles() {
    let keys = mint_keys();
    let config = OidcToolkitConfig::zitadel(
        "https://issuer.example",
        "toolkit-api",
        "client",
        "http://localhost/callback",
    )
    .with_static_jwks(&keys.jwks);
    let auth = OidcAuth::new(config);
    let jwt = token(
        &keys,
        json!({
            "iss": "https://issuer.example",
            "aud": "toolkit-api",
            "sub": "sub-1",
            "email": "ada@example.com",
            "name": "Ada",
            "exp": now() + 600,
            "iat": now(),
            "roles": ["user", "admin"],
        }),
    );
    let claims = auth.verify_token(&jwt).unwrap();
    assert_eq!(claims.subject, "sub-1");
    assert_eq!(claims.email.as_deref(), Some("ada@example.com"));
    assert_eq!(claims.display_name.as_deref(), Some("Ada"));
    assert!(claims.roles.contains(&"user".into()));
    assert!(claims.roles.contains(&"admin".into()));
}

#[test]
fn zitadel_roles_from_another_project_are_ignored() {
    let keys = mint_keys();
    let auth = OidcAuth::new(
        OidcToolkitConfig::zitadel(
            "https://issuer.example",
            "project-app",
            "client",
            "http://localhost/callback",
        )
        .with_static_jwks(&keys.jwks),
    );
    let jwt = token(
        &keys,
        json!({
            "iss": "https://issuer.example",
            "aud": "project-app",
            "sub": "sub-1",
            "exp": now() + 600,
            "iat": now(),
            "urn:zitadel:iam:org:project:project-app:roles": { "user": { "org": "org-1" } },
            "urn:zitadel:iam:org:project:project-other:roles": { "admin": { "org": "org-2" } },
        }),
    );
    let claims = auth.verify_token(&jwt).unwrap();
    assert_eq!(claims.roles, ["user"]);
    assert!(!claims.roles.iter().any(|role| role == "admin"));
}

#[test]
fn expired_and_wrong_audience_tokens_are_rejected() {
    let keys = mint_keys();
    let auth = OidcAuth::new(
        OidcToolkitConfig::new(
            "https://issuer.example",
            "toolkit-api",
            "client",
            "http://localhost/callback",
        )
        .with_static_jwks(&keys.jwks),
    );
    let expired = token(
        &keys,
        json!({
            "iss": "https://issuer.example",
            "aud": "toolkit-api",
            "sub": "sub-1",
            "exp": now() - 120,
            "iat": now() - 180,
        }),
    );
    assert!(auth.verify_token(&expired).is_err());
    let wrong_aud = token(
        &keys,
        json!({
            "iss": "https://issuer.example",
            "aud": "other-api",
            "sub": "sub-1",
            "exp": now() + 600,
        }),
    );
    assert!(auth.verify_token(&wrong_aud).is_err());
}

#[test]
fn dev_bypass_stays_off_until_explicitly_enabled() {
    let keys = mint_keys();
    let closed = OidcAuth::new(
        OidcToolkitConfig::new(
            "https://issuer.example",
            "toolkit-api",
            "client",
            "http://localhost/callback",
        )
        .with_static_jwks(&keys.jwks),
    );
    assert!(closed
        .resolve_headers(None, &[("x-user-id".into(), "alice".into())])
        .is_err());

    let open = OidcAuth::new(
        OidcToolkitConfig::new(
            "https://issuer.example",
            "toolkit-api",
            "client",
            "http://localhost/callback",
        )
        .with_static_jwks(&keys.jwks)
        .with_dev_bypass(true),
    );
    let claims = open
        .resolve_headers(
            None,
            &[
                ("x-user-id".into(), "alice".into()),
                ("x-roles".into(), "user".into()),
            ],
        )
        .unwrap();
    assert_eq!(claims.subject, "alice");
}

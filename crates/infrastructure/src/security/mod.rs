use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher as _, PasswordVerifier, SaltString};
use argon2::Argon2;
use async_trait::async_trait;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use nuvio_application::ports::{GeneratedTokenPair, PasswordHasher, TokenService};
use nuvio_domain::auth::AuthenticatedIdentity;
use nuvio_domain::DomainError;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Debug, Default, Clone)]
pub struct Argon2PasswordHasher;

#[async_trait]
impl PasswordHasher for Argon2PasswordHasher {
    async fn hash_password(&self, password: String) -> Result<String, DomainError> {
        tokio::task::spawn_blocking(move || {
            let salt = SaltString::generate(&mut OsRng);
            Argon2::default()
                .hash_password(password.as_bytes(), &salt)
                .map(|h| h.to_string())
                .map_err(|e| DomainError::Internal(format!("password hash error: {e}")))
        })
        .await
        .map_err(|e| DomainError::Internal(format!("hash task join error: {e}")))?
    }

    async fn verify_password(&self, password: String, hash: String) -> Result<bool, DomainError> {
        tokio::task::spawn_blocking(move || {
            let parsed = PasswordHash::new(&hash)
                .map_err(|e| DomainError::Internal(format!("invalid password hash: {e}")))?;
            Ok(Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok())
        })
        .await
        .map_err(|e| DomainError::Internal(format!("verify task join error: {e}")))?
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AccessTokenClaims {
    sub: Uuid,
    email: String,
    iss: String,
    aud: String,
    iat: i64,
    exp: i64,
}

#[derive(Clone)]
pub struct JwtTokenService {
    encoding_key: EncodingKey,
    decoding_key: DecodingKey,
    issuer: String,
    access_token_ttl_secs: u64,
}

impl JwtTokenService {
    pub fn new(
        jwt_secret: &str,
        issuer: String,
        access_token_ttl_secs: u64,
    ) -> jsonwebtoken::errors::Result<Self> {
        Ok(Self {
            encoding_key: EncodingKey::from_secret(jwt_secret.as_bytes())?,
            decoding_key: DecodingKey::from_secret(jwt_secret.as_bytes())?,
            issuer,
            access_token_ttl_secs,
        })
    }
}

impl TokenService for JwtTokenService {
    fn access_token_ttl_secs(&self) -> u64 {
        self.access_token_ttl_secs
    }

    fn mint_access_token(&self, user_id: Uuid, email: &str) -> Result<String, DomainError> {
        let now = Utc::now().timestamp();
        let claims = AccessTokenClaims {
            sub: user_id,
            email: email.to_string(),
            iss: self.issuer.clone(),
            aud: "nuvio-client".to_string(),
            iat: now,
            exp: now + self.access_token_ttl_secs as i64,
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding_key)
            .map_err(|e| DomainError::Internal(format!("jwt encode error: {e}")))
    }

    fn verify_access_token(&self, token: &str) -> Result<AuthenticatedIdentity, DomainError> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_audience(&["nuvio-client"]);
        validation.set_issuer(&[&self.issuer]);

        decode::<AccessTokenClaims>(token, &self.decoding_key, &validation)
            .map(|data| AuthenticatedIdentity {
                user_id: data.claims.sub,
                email: data.claims.email,
            })
            .map_err(|_| DomainError::Unauthorized("invalid or expired access token".into()))
    }

    fn generate_refresh_token(&self) -> GeneratedTokenPair {
        let mut bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut bytes);
        let raw_token = URL_SAFE_NO_PAD.encode(bytes);
        let token_hash = self.hash_opaque_token(&raw_token);
        GeneratedTokenPair {
            raw_token,
            token_hash,
        }
    }

    fn hash_opaque_token(&self, raw: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(raw.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    fn generate_tv_login_code(&self) -> String {
        const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
        let mut raw = [0u8; 8];
        rand::thread_rng().fill_bytes(&mut raw);
        let chars: Vec<char> = raw
            .iter()
            .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
            .collect();
        format!(
            "{}-{}",
            chars[..4].iter().collect::<String>(),
            chars[4..].iter().collect::<String>()
        )
    }

    fn generate_device_nonce(&self) -> String {
        let mut bytes = [0u8; 24];
        rand::thread_rng().fill_bytes(&mut bytes);
        URL_SAFE_NO_PAD.encode(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn argon2_hashes_and_verifies() {
        let hasher = Argon2PasswordHasher;
        let hash = hasher
            .hash_password("correct-horse-battery".into())
            .await
            .unwrap();
        assert!(hasher
            .verify_password("correct-horse-battery".into(), hash.clone())
            .await
            .unwrap());
        assert!(!hasher
            .verify_password("wrong-password".into(), hash)
            .await
            .unwrap());
    }

    #[test]
    fn jwt_rejects_empty_secret_at_construction() {
        assert!(JwtTokenService::new("", "http://localhost:8080".into(), 900).is_err());
    }

    #[test]
    fn jwt_mints_verifies_and_rejects_tampered() {
        let svc = JwtTokenService::new(
            "super-secret-test-key-that-is-over-32-bytes",
            "http://localhost:8080".into(),
            900,
        )
        .unwrap();
        let uid = Uuid::new_v4();
        let token = svc.mint_access_token(uid, "user@example.com").unwrap();
        let ident = svc.verify_access_token(&token).unwrap();
        assert_eq!(ident.user_id, uid);
        assert_eq!(ident.email, "user@example.com");

        let tampered = format!("{token}x");
        assert!(svc.verify_access_token(&tampered).is_err());

        let code = svc.generate_tv_login_code();
        assert_eq!(code.len(), 9);
        assert_eq!(&code[4..5], "-");
    }
}

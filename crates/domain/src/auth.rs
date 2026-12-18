use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::DomainError;

pub const MIN_PASSWORD_LEN: usize = 8;
pub const MAX_PASSWORD_LEN: usize = 128;

/// Validated, normalized (trimmed + lowercase) email address value object.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Email(String);

impl Email {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim().to_ascii_lowercase();
        let Some((local, domain)) = trimmed.split_once('@') else {
            return Err(DomainError::Validation("invalid email address".into()));
        };
        if local.is_empty()
            || domain.is_empty()
            || !domain.contains('.')
            || trimmed.len() > 254
            || trimmed.chars().any(char::is_whitespace)
        {
            return Err(DomainError::Validation("invalid email address".into()));
        }
        Ok(Self(trimmed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

/// Validated plaintext password (never persisted directly).
#[derive(Debug, Clone)]
pub struct PlainPassword(String);

impl PlainPassword {
    pub fn parse(raw: String) -> Result<Self, DomainError> {
        let len = raw.chars().count();
        if len < MIN_PASSWORD_LEN {
            return Err(DomainError::Validation(format!(
                "password must be at least {MIN_PASSWORD_LEN} characters"
            )));
        }
        if len > MAX_PASSWORD_LEN {
            return Err(DomainError::Validation(format!(
                "password must be at most {MAX_PASSWORD_LEN} characters"
            )));
        }
        Ok(Self(raw))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

#[derive(Debug, Clone)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub password_hash: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct UserProfileSummary {
    pub id: Uuid,
    pub email: String,
    pub created_at: DateTime<Utc>,
}

impl From<&User> for UserProfileSummary {
    fn from(user: &User) -> Self {
        Self {
            id: user.id,
            email: user.email.clone(),
            created_at: user.created_at,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeviceMetadata {
    pub client_name: Option<String>,
    pub client_version: Option<String>,
    pub platform: Option<String>,
    pub device_name: Option<String>,
    pub installation_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewRefreshSession {
    pub user_id: Uuid,
    pub token_hash: String,
    pub family_id: Uuid,
    pub device: DeviceMetadata,
    pub user_agent: Option<String>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ActiveSession {
    pub session_id: Uuid,
    pub client_name: Option<String>,
    pub client_version: Option<String>,
    pub platform: Option<String>,
    pub device_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_active_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct AuthTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: u64,
    pub user: UserProfileSummary,
}

#[derive(Debug, Clone)]
pub struct AuthenticatedIdentity {
    pub user_id: Uuid,
    pub email: String,
}

#[derive(Debug, Clone)]
pub struct TvLoginChallenge {
    pub code: String,
    pub device_nonce: String,
    pub poll_interval_seconds: i32,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct TvLoginStatus {
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub poll_interval_seconds: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_valid_email() {
        let email = Email::parse("  Alice@Example.COM ").unwrap();
        assert_eq!(email.as_str(), "alice@example.com");
    }

    #[test]
    fn rejects_invalid_emails() {
        assert!(Email::parse("not-an-email").is_err());
        assert!(Email::parse("@example.com").is_err());
        assert!(Email::parse("a@localhost").is_err());
        assert!(Email::parse("a b@example.com").is_err());
    }

    #[test]
    fn validates_password_bounds() {
        assert!(PlainPassword::parse("short".into()).is_err());
        assert!(PlainPassword::parse("validpass123".into()).is_ok());
    }
}

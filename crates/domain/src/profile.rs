use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::DomainError;

pub const MIN_PROFILE_INDEX: i32 = 1;
pub const MAX_PROFILE_INDEX: i32 = 6;

/// Validated profile slot index (1..=6). Profile 1 is always the primary profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProfileIndex(i32);

impl ProfileIndex {
    pub fn parse(raw: i32) -> Result<Self, DomainError> {
        if !(MIN_PROFILE_INDEX..=MAX_PROFILE_INDEX).contains(&raw) {
            return Err(DomainError::Validation(format!(
                "profile_index must be between {MIN_PROFILE_INDEX} and {MAX_PROFILE_INDEX}"
            )));
        }
        Ok(Self(raw))
    }

    pub fn value(self) -> i32 {
        self.0
    }

    pub fn is_primary(self) -> bool {
        self.0 == 1
    }
}

/// A write addresses a slot and, when available, the exact profile that owned it.
#[derive(Debug, Clone, Copy)]
pub struct ProfileWrite {
    pub index: ProfileIndex,
    pub expected_id: Option<Uuid>,
}

impl ProfileWrite {
    pub fn new(index: i32, expected_id: Option<Uuid>) -> Result<Self, DomainError> {
        Ok(Self {
            index: ProfileIndex::parse(index)?,
            expected_id,
        })
    }

    pub fn check_owner(self, current_id: Uuid) -> Result<(), DomainError> {
        if self.expected_id.is_some_and(|id| id != current_id) {
            return Err(DomainError::Conflict("profile identity changed".into()));
        }
        Ok(())
    }

    pub fn effective_index(self, use_primary: bool) -> i32 {
        if use_primary {
            MIN_PROFILE_INDEX
        } else {
            self.index.value()
        }
    }
}

/// Validated 4-digit numeric profile PIN.
#[derive(Debug, Clone)]
pub struct ProfilePin(String);

impl ProfilePin {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.len() != 4 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DomainError::Validation(
                "PIN must be exactly 4 numeric digits".into(),
            ));
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub id: Uuid,
    pub user_id: Uuid,
    pub profile_index: i32,
    pub name: String,
    pub avatar_color_hex: String,
    pub avatar_id: Option<String>,
    pub avatar_url: Option<String>,
    pub profile_background_id: Option<String>,
    pub profile_background_url: Option<String>,
    pub uses_primary_addons: bool,
    pub uses_primary_plugins: bool,
    pub pin_enabled: bool,
    pub pin_hash: Option<String>,
    pub failed_pin_attempts: i32,
    pub pin_locked_until: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Public-safe profile view (never exposes `pin_hash`).
#[derive(Debug, Clone)]
pub struct ProfileSummary {
    pub id: Uuid,
    pub profile_index: i32,
    pub name: String,
    pub avatar_color_hex: String,
    pub avatar_id: Option<String>,
    pub avatar_url: Option<String>,
    pub profile_background_id: Option<String>,
    pub profile_background_url: Option<String>,
    pub uses_primary_addons: bool,
    pub uses_primary_plugins: bool,
    pub pin_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Profile> for ProfileSummary {
    fn from(p: Profile) -> Self {
        Self {
            id: p.id,
            profile_index: p.profile_index,
            name: p.name,
            avatar_color_hex: p.avatar_color_hex,
            avatar_id: p.avatar_id,
            avatar_url: p.avatar_url,
            profile_background_id: p.profile_background_id,
            profile_background_url: p.profile_background_url,
            uses_primary_addons: p.uses_primary_addons,
            uses_primary_plugins: p.uses_primary_plugins,
            pin_enabled: p.pin_enabled,
            created_at: p.created_at,
            updated_at: p.updated_at,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UpsertProfileInput {
    pub profile_index: ProfileIndex,
    pub name: String,
    pub avatar_color_hex: String,
    pub avatar_id: Option<String>,
    pub avatar_url: Option<String>,
    pub profile_background_id: Option<String>,
    pub profile_background_url: Option<String>,
    pub avatar_url_provided: bool,
    pub background_provided: bool,
    pub uses_primary_addons: bool,
    pub uses_primary_plugins: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinVerificationOutcome {
    pub unlocked: bool,
    pub retry_after_seconds: i64,
}

#[derive(Debug, Clone)]
pub struct AvatarCatalogEntry {
    pub id: String,
    pub display_name: String,
    pub storage_path: String,
    pub category: String,
    pub sort_order: i32,
    pub bg_color: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_profile_index_bounds() {
        assert!(ProfileIndex::parse(0).is_err());
        assert!(ProfileIndex::parse(7).is_err());
        assert!(ProfileIndex::parse(1).unwrap().is_primary());
        assert!(!ProfileIndex::parse(6).unwrap().is_primary());
    }

    #[test]
    fn guarded_writes_reject_replaced_profiles_but_legacy_writes_still_work() {
        let original = Uuid::new_v4();
        let replacement = Uuid::new_v4();
        let write = ProfileWrite::new(2, Some(original)).unwrap();
        assert!(write.check_owner(original).is_ok());
        assert!(matches!(
            write.check_owner(replacement),
            Err(DomainError::Conflict(_))
        ));
        assert!(ProfileWrite::new(2, None)
            .unwrap()
            .check_owner(replacement)
            .is_ok());
        assert!(ProfileWrite::new(0, Some(original)).is_err());
        assert_eq!(write.effective_index(false), 2);
        assert_eq!(write.effective_index(true), 1);
    }

    #[test]
    fn validates_four_digit_pin() {
        assert!(ProfilePin::parse("1234").is_ok());
        assert!(ProfilePin::parse(" 0042 ").is_ok());
        assert!(ProfilePin::parse("123").is_err());
        assert!(ProfilePin::parse("12345").is_err());
        assert!(ProfilePin::parse("12ab").is_err());
    }
}

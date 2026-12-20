use std::sync::Arc;

use chrono::{Duration, Utc};
use nuvio_domain::profile::{
    AvatarCatalogEntry, PinVerificationOutcome, ProfileIndex, ProfilePin, ProfileSummary,
    UpsertProfileInput,
};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{AuthRepository, PasswordHasher, ProfileRepository};

const MAX_FAILED_ATTEMPTS_BEFORE_SHORT_LOCK: i32 = 5;
const MAX_FAILED_ATTEMPTS_BEFORE_LONG_LOCK: i32 = 10;
const SHORT_LOCK_SECS: i64 = 60;
const LONG_LOCK_SECS: i64 = 300;

#[derive(Debug, Clone)]
pub struct UpsertProfileCommand {
    pub profile_index: i32,
    pub name: String,
    pub avatar_color_hex: Option<String>,
    pub avatar_id: Option<String>,
    pub avatar_url: Option<String>,
    pub profile_background_id: Option<String>,
    pub profile_background_url: Option<String>,
    pub avatar_url_provided: bool,
    pub background_provided: bool,
    pub uses_primary_addons: bool,
    pub uses_primary_plugins: bool,
}

#[derive(Clone)]
pub struct ProfileService {
    profiles: Arc<dyn ProfileRepository>,
    auth_repo: Arc<dyn AuthRepository>,
    hasher: Arc<dyn PasswordHasher>,
}

impl ProfileService {
    pub fn new(
        profiles: Arc<dyn ProfileRepository>,
        auth_repo: Arc<dyn AuthRepository>,
        hasher: Arc<dyn PasswordHasher>,
    ) -> Self {
        Self {
            profiles,
            auth_repo,
            hasher,
        }
    }

    pub async fn list_profiles(&self, user_id: Uuid) -> Result<Vec<ProfileSummary>, DomainError> {
        let rows = self.profiles.list_profiles(user_id).await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// Upserts supplied profiles without deleting omitted profiles.
    pub async fn upsert_profiles(
        &self,
        user_id: Uuid,
        commands: Vec<UpsertProfileCommand>,
    ) -> Result<Vec<ProfileSummary>, DomainError> {
        let mut inputs = Vec::with_capacity(commands.len());
        for cmd in commands {
            let idx = ProfileIndex::parse(cmd.profile_index)?;
            let name = cmd.name.trim().chars().take(64).collect::<String>();
            let avatar_color_hex = cmd
                .avatar_color_hex
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("#1E88E5")
                .to_string();

            let avatar_url = cmd
                .avatar_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let avatar_id = if avatar_url.is_some() {
                None
            } else {
                cmd.avatar_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            };

            let background_url = cmd
                .profile_background_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(url) = background_url {
                if url.len() > 2048
                    || url.chars().any(char::is_whitespace)
                    || !(url.starts_with("https://") || url.starts_with("http://"))
                {
                    return Err(DomainError::Validation("invalid background URL".into()));
                }
            }
            inputs.push(UpsertProfileInput {
                profile_index: idx,
                name,
                avatar_color_hex,
                avatar_id,
                avatar_url,
                avatar_url_provided: cmd.avatar_url_provided,
                background_provided: cmd.background_provided,
                profile_background_id: if background_url.is_some() {
                    None
                } else {
                    cmd.profile_background_id
                },
                profile_background_url: background_url.map(str::to_owned),
                uses_primary_addons: !idx.is_primary() && cmd.uses_primary_addons,
                uses_primary_plugins: !idx.is_primary() && cmd.uses_primary_plugins,
            });
        }

        let updated = self.profiles.upsert_profiles(user_id, &inputs).await?;
        Ok(updated.into_iter().map(Into::into).collect())
    }

    pub async fn delete_profile(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
    ) -> Result<(), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        if idx.is_primary() {
            return Err(DomainError::Validation(
                "primary profile (1) cannot be deleted".into(),
            ));
        }

        let deleted = self
            .profiles
            .delete_profile_and_scoped_data(user_id, idx.value())
            .await?;
        if !deleted {
            return Err(DomainError::NotFound("profile not found".into()));
        }
        Ok(())
    }

    pub async fn set_pin(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        current_pin: Option<&str>,
        new_pin: &str,
    ) -> Result<(), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let parsed_new = ProfilePin::parse(new_pin)?;

        let profile = self
            .profiles
            .get_profile(user_id, idx.value())
            .await?
            .ok_or_else(|| DomainError::NotFound("profile not found".into()))?;

        if profile.pin_enabled {
            if let Some(existing_hash) = profile.pin_hash {
                let supplied = current_pin.ok_or_else(|| {
                    DomainError::Validation("current PIN is required to change PIN".into())
                })?;
                let parsed_current = ProfilePin::parse(supplied)?;
                let ok = self
                    .hasher
                    .verify_password(parsed_current.into_inner(), existing_hash)
                    .await?;
                if !ok {
                    return Err(DomainError::Unauthorized("invalid current PIN".into()));
                }
            }
        }

        let new_hash = self.hasher.hash_password(parsed_new.into_inner()).await?;
        self.profiles
            .set_profile_pin(user_id, idx.value(), Some(&new_hash))
            .await?;
        Ok(())
    }

    pub async fn verify_pin(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        pin: &str,
    ) -> Result<PinVerificationOutcome, DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let parsed_pin = ProfilePin::parse(pin)?;

        let profile = self
            .profiles
            .get_profile(user_id, idx.value())
            .await?
            .ok_or_else(|| DomainError::NotFound("profile not found".into()))?;

        if !profile.pin_enabled {
            return Ok(PinVerificationOutcome {
                unlocked: true,
                retry_after_seconds: 0,
            });
        }

        let now = Utc::now();
        if let Some(locked_until) = profile.pin_locked_until {
            if locked_until > now {
                return Ok(PinVerificationOutcome {
                    unlocked: false,
                    retry_after_seconds: (locked_until - now).num_seconds().max(1),
                });
            }
        }

        let Some(existing_hash) = profile.pin_hash else {
            return Ok(PinVerificationOutcome {
                unlocked: true,
                retry_after_seconds: 0,
            });
        };

        let matched = self
            .hasher
            .verify_password(parsed_pin.into_inner(), existing_hash)
            .await?;

        if matched {
            self.profiles
                .reset_pin_failures(user_id, idx.value())
                .await?;
            return Ok(PinVerificationOutcome {
                unlocked: true,
                retry_after_seconds: 0,
            });
        }

        let next_attempts = profile.failed_pin_attempts + 1;
        let lock_secs = if next_attempts >= MAX_FAILED_ATTEMPTS_BEFORE_LONG_LOCK {
            LONG_LOCK_SECS
        } else if next_attempts >= MAX_FAILED_ATTEMPTS_BEFORE_SHORT_LOCK {
            SHORT_LOCK_SECS
        } else {
            0
        };
        let locked_until = if lock_secs > 0 {
            Some(now + Duration::seconds(lock_secs))
        } else {
            None
        };

        self.profiles
            .record_pin_failure(user_id, idx.value(), next_attempts, locked_until)
            .await?;

        Ok(PinVerificationOutcome {
            unlocked: false,
            retry_after_seconds: lock_secs,
        })
    }

    pub async fn clear_pin(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        current_pin: Option<&str>,
    ) -> Result<(), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        let profile = self
            .profiles
            .get_profile(user_id, idx.value())
            .await?
            .ok_or_else(|| DomainError::NotFound("profile not found".into()))?;

        if profile.pin_enabled {
            if let Some(existing_hash) = profile.pin_hash {
                let supplied = current_pin.ok_or_else(|| {
                    DomainError::Validation("current PIN is required to remove PIN".into())
                })?;
                let parsed = ProfilePin::parse(supplied)?;
                let ok = self
                    .hasher
                    .verify_password(parsed.into_inner(), existing_hash)
                    .await?;
                if !ok {
                    return Err(DomainError::Unauthorized("invalid current PIN".into()));
                }
            }
        }

        self.profiles
            .set_profile_pin(user_id, idx.value(), None)
            .await?;
        Ok(())
    }

    pub async fn clear_pin_with_password(
        &self,
        user_id: Uuid,
        raw_profile_index: i32,
        account_password: &str,
    ) -> Result<(), DomainError> {
        let idx = ProfileIndex::parse(raw_profile_index)?;
        if account_password.trim().is_empty() {
            return Err(DomainError::Validation(
                "account password is required".into(),
            ));
        }

        let user = self
            .auth_repo
            .find_user_by_id(user_id)
            .await?
            .ok_or_else(|| DomainError::Unauthorized("user not found".into()))?;

        let ok = self
            .hasher
            .verify_password(account_password.to_string(), user.password_hash)
            .await?;
        if !ok {
            return Err(DomainError::Unauthorized("invalid account password".into()));
        }

        let updated = self
            .profiles
            .set_profile_pin(user_id, idx.value(), None)
            .await?;
        if !updated {
            return Err(DomainError::NotFound("profile not found".into()));
        }
        Ok(())
    }

    pub async fn list_avatar_catalog(&self) -> Result<Vec<AvatarCatalogEntry>, DomainError> {
        self.profiles.list_avatar_catalog().await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::DateTime;
    use nuvio_domain::auth::{ActiveSession, NewRefreshSession, TvLoginStatus, User};
    use nuvio_domain::profile::Profile;

    use super::*;
    use crate::ports::RotatedSession;

    #[derive(Default)]
    struct InMemoryProfileRepo {
        profiles: Mutex<HashMap<(Uuid, i32), Profile>>,
    }

    impl InMemoryProfileRepo {
        fn seed_primary(&self, user_id: Uuid) {
            let now = Utc::now();
            self.profiles.lock().unwrap().insert(
                (user_id, 1),
                Profile {
                    id: Uuid::new_v4(),
                    user_id,
                    profile_index: 1,
                    name: "Profile 1".into(),
                    avatar_color_hex: "#1E88E5".into(),
                    avatar_id: None,
                    avatar_url: None,
                    profile_background_id: None,
                    profile_background_url: None,
                    uses_primary_addons: false,
                    uses_primary_plugins: false,
                    pin_enabled: false,
                    pin_hash: None,
                    failed_pin_attempts: 0,
                    pin_locked_until: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
    }

    #[async_trait]
    impl ProfileRepository for InMemoryProfileRepo {
        async fn list_profiles(&self, user_id: Uuid) -> Result<Vec<Profile>, DomainError> {
            let mut list: Vec<Profile> = self
                .profiles
                .lock()
                .unwrap()
                .values()
                .filter(|p| p.user_id == user_id)
                .cloned()
                .collect();
            list.sort_by_key(|p| p.profile_index);
            Ok(list)
        }

        async fn get_profile(
            &self,
            user_id: Uuid,
            profile_index: i32,
        ) -> Result<Option<Profile>, DomainError> {
            Ok(self
                .profiles
                .lock()
                .unwrap()
                .get(&(user_id, profile_index))
                .cloned())
        }

        async fn upsert_profiles(
            &self,
            user_id: Uuid,
            inputs: &[UpsertProfileInput],
        ) -> Result<Vec<Profile>, DomainError> {
            let now = Utc::now();
            {
                let mut map = self.profiles.lock().unwrap();
                for inp in inputs {
                    map.entry((user_id, inp.profile_index.value()))
                        .and_modify(|p| {
                            p.name = inp.name.clone();
                            p.avatar_color_hex = inp.avatar_color_hex.clone();
                            p.uses_primary_addons = inp.uses_primary_addons;
                            p.uses_primary_plugins = inp.uses_primary_plugins;
                            p.updated_at = now;
                        })
                        .or_insert_with(|| Profile {
                            id: Uuid::new_v4(),
                            user_id,
                            profile_index: inp.profile_index.value(),
                            name: inp.name.clone(),
                            avatar_color_hex: inp.avatar_color_hex.clone(),
                            avatar_id: inp.avatar_id.clone(),
                            avatar_url: inp.avatar_url.clone(),
                            profile_background_id: inp.profile_background_id.clone(),
                            profile_background_url: inp.profile_background_url.clone(),
                            uses_primary_addons: inp.uses_primary_addons,
                            uses_primary_plugins: inp.uses_primary_plugins,
                            pin_enabled: false,
                            pin_hash: None,
                            failed_pin_attempts: 0,
                            pin_locked_until: None,
                            created_at: now,
                            updated_at: now,
                        });
                }
            }
            self.list_profiles(user_id).await
        }

        async fn delete_profile_and_scoped_data(
            &self,
            user_id: Uuid,
            profile_index: i32,
        ) -> Result<bool, DomainError> {
            Ok(self
                .profiles
                .lock()
                .unwrap()
                .remove(&(user_id, profile_index))
                .is_some())
        }

        async fn set_profile_pin(
            &self,
            user_id: Uuid,
            profile_index: i32,
            pin_hash: Option<&str>,
        ) -> Result<bool, DomainError> {
            let mut map = self.profiles.lock().unwrap();
            let Some(p) = map.get_mut(&(user_id, profile_index)) else {
                return Ok(false);
            };
            p.pin_enabled = pin_hash.is_some();
            p.pin_hash = pin_hash.map(ToString::to_string);
            p.failed_pin_attempts = 0;
            p.pin_locked_until = None;
            Ok(true)
        }

        async fn set_profile_avatar_url(
            &self,
            user_id: Uuid,
            profile_index: i32,
            avatar_url: &str,
        ) -> Result<bool, DomainError> {
            let mut map = self.profiles.lock().unwrap();
            let Some(p) = map.get_mut(&(user_id, profile_index)) else {
                return Ok(false);
            };
            p.avatar_url = Some(avatar_url.to_string());
            p.avatar_id = None;
            Ok(true)
        }

        async fn record_pin_failure(
            &self,
            user_id: Uuid,
            profile_index: i32,
            failed_attempts: i32,
            locked_until: Option<DateTime<Utc>>,
        ) -> Result<(), DomainError> {
            if let Some(p) = self
                .profiles
                .lock()
                .unwrap()
                .get_mut(&(user_id, profile_index))
            {
                p.failed_pin_attempts = failed_attempts;
                p.pin_locked_until = locked_until;
            }
            Ok(())
        }

        async fn reset_pin_failures(
            &self,
            user_id: Uuid,
            profile_index: i32,
        ) -> Result<(), DomainError> {
            if let Some(p) = self
                .profiles
                .lock()
                .unwrap()
                .get_mut(&(user_id, profile_index))
            {
                p.failed_pin_attempts = 0;
                p.pin_locked_until = None;
            }
            Ok(())
        }

        async fn list_avatar_catalog(&self) -> Result<Vec<AvatarCatalogEntry>, DomainError> {
            Ok(vec![])
        }
    }

    struct StubAuthRepo {
        user: User,
    }

    #[async_trait]
    impl AuthRepository for StubAuthRepo {
        async fn create_user_with_default_profile(
            &self,
            _: &str,
            _: &str,
        ) -> Result<User, DomainError> {
            unimplemented!()
        }
        async fn find_user_by_email(&self, _: &str) -> Result<Option<User>, DomainError> {
            Ok(Some(self.user.clone()))
        }
        async fn find_user_by_id(&self, id: Uuid) -> Result<Option<User>, DomainError> {
            Ok((id == self.user.id).then(|| self.user.clone()))
        }
        async fn delete_user(&self, _: Uuid) -> Result<bool, DomainError> {
            Ok(false)
        }
        async fn create_refresh_session(&self, _: &NewRefreshSession) -> Result<Uuid, DomainError> {
            unimplemented!()
        }
        async fn rotate_refresh_session(
            &self,
            _: &str,
            _: &str,
            _: DateTime<Utc>,
        ) -> Result<RotatedSession, DomainError> {
            unimplemented!()
        }
        async fn revoke_refresh_token(&self, _: &str) -> Result<(), DomainError> {
            Ok(())
        }
        async fn list_active_sessions(&self, _: Uuid) -> Result<Vec<ActiveSession>, DomainError> {
            Ok(vec![])
        }
        async fn create_tv_login_session(
            &self,
            _: &str,
            _: &str,
            _: Option<&str>,
            _: DateTime<Utc>,
        ) -> Result<i32, DomainError> {
            unimplemented!()
        }
        async fn poll_tv_login_session(
            &self,
            _: &str,
            _: &str,
        ) -> Result<TvLoginStatus, DomainError> {
            unimplemented!()
        }
        async fn approve_tv_login_session(&self, _: &str, _: Uuid) -> Result<(), DomainError> {
            unimplemented!()
        }
        async fn consume_tv_login_session(&self, _: &str, _: &str) -> Result<User, DomainError> {
            unimplemented!()
        }
    }

    struct FakeHasher;

    #[async_trait]
    impl PasswordHasher for FakeHasher {
        async fn hash_password(&self, password: String) -> Result<String, DomainError> {
            Ok(format!("h:{password}"))
        }
        async fn verify_password(
            &self,
            password: String,
            hash: String,
        ) -> Result<bool, DomainError> {
            Ok(hash == format!("h:{password}"))
        }
    }

    #[tokio::test]
    async fn cannot_delete_primary_profile_and_upsert_preserves_existing() {
        let user_id = Uuid::new_v4();
        let repo = Arc::new(InMemoryProfileRepo::default());
        repo.seed_primary(user_id);

        let svc = ProfileService::new(
            repo,
            Arc::new(StubAuthRepo {
                user: User {
                    id: user_id,
                    email: "a@b.com".into(),
                    password_hash: "h:secret123".into(),
                    is_active: true,
                    created_at: Utc::now(),
                },
            }),
            Arc::new(FakeHasher),
        );

        assert!(matches!(
            svc.delete_profile(user_id, 1).await,
            Err(DomainError::Validation(_))
        ));

        // Upsert profile 2 — profile 1 must remain intact
        let list = svc
            .upsert_profiles(
                user_id,
                vec![UpsertProfileCommand {
                    profile_index: 2,
                    name: "Kids".into(),
                    avatar_color_hex: None,
                    avatar_id: None,
                    avatar_url: None,
                    avatar_url_provided: false,
                    background_provided: true,
                    profile_background_id: Some("sky-ember".into()),
                    profile_background_url: None,
                    uses_primary_addons: true,
                    uses_primary_plugins: false,
                }],
            )
            .await
            .unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].name, "Kids");
        assert_eq!(list[1].profile_background_id.as_deref(), Some("sky-ember"));
        assert!(list[1].uses_primary_addons);

        svc.delete_profile(user_id, 2).await.unwrap();
        assert_eq!(svc.list_profiles(user_id).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn pin_lockout_backoff_and_password_recovery() {
        let user_id = Uuid::new_v4();
        let repo = Arc::new(InMemoryProfileRepo::default());
        repo.seed_primary(user_id);

        let svc = ProfileService::new(
            repo,
            Arc::new(StubAuthRepo {
                user: User {
                    id: user_id,
                    email: "a@b.com".into(),
                    password_hash: "h:account-pass".into(),
                    is_active: true,
                    created_at: Utc::now(),
                },
            }),
            Arc::new(FakeHasher),
        );

        svc.set_pin(user_id, 1, None, "4321").await.unwrap();
        assert!(svc.verify_pin(user_id, 1, "4321").await.unwrap().unlocked);

        // 5 consecutive wrong attempts trigger 60s lockout
        for attempt in 1..=5 {
            let outcome = svc.verify_pin(user_id, 1, "0000").await.unwrap();
            assert!(!outcome.unlocked);
            if attempt < 5 {
                assert_eq!(outcome.retry_after_seconds, 0);
            } else {
                assert_eq!(outcome.retry_after_seconds, 60);
            }
        }

        // Even correct PIN is rejected while locked out
        let locked = svc.verify_pin(user_id, 1, "4321").await.unwrap();
        assert!(!locked.unlocked);
        assert!(locked.retry_after_seconds > 0);

        // Account password recovery clears the PIN and lockout
        assert!(matches!(
            svc.clear_pin_with_password(user_id, 1, "wrong-pass").await,
            Err(DomainError::Unauthorized(_))
        ));
        svc.clear_pin_with_password(user_id, 1, "account-pass")
            .await
            .unwrap();
        assert!(svc.verify_pin(user_id, 1, "9999").await.unwrap().unlocked);
    }
}

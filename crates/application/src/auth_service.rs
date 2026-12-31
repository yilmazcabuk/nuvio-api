use std::sync::Arc;

use chrono::{Duration, Utc};
use nuvio_domain::auth::{
    ActiveSession, AuthTokens, AuthenticatedIdentity, DeviceMetadata, Email, NewRefreshSession,
    PlainPassword, User, UserProfileSummary,
};
use nuvio_domain::DomainError;
use uuid::Uuid;

use crate::ports::{AuthRepository, PasswordHasher, TokenService};

#[derive(Debug, Clone)]
pub struct AuthPolicy {
    pub signup_enabled: bool,
    pub refresh_token_ttl_days: i64,
}

#[derive(Debug, Clone)]
pub struct SignupCommand {
    pub email: String,
    pub password: String,
    pub device: DeviceMetadata,
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LoginCommand {
    pub email: String,
    pub password: String,
    pub device: DeviceMetadata,
    pub user_agent: Option<String>,
}

#[derive(Clone)]
pub struct AuthService {
    repo: Arc<dyn AuthRepository>,
    hasher: Arc<dyn PasswordHasher>,
    tokens: Arc<dyn TokenService>,
    policy: AuthPolicy,
}

impl AuthService {
    pub fn new(
        repo: Arc<dyn AuthRepository>,
        hasher: Arc<dyn PasswordHasher>,
        tokens: Arc<dyn TokenService>,
        policy: AuthPolicy,
    ) -> Self {
        Self {
            repo,
            hasher,
            tokens,
            policy,
        }
    }

    pub fn verify_access_token(&self, token: &str) -> Result<AuthenticatedIdentity, DomainError> {
        self.tokens.verify_access_token(token)
    }

    pub async fn signup(&self, cmd: SignupCommand) -> Result<AuthTokens, DomainError> {
        if !self.policy.signup_enabled {
            return Err(DomainError::Forbidden(
                "signups are disabled on this server".into(),
            ));
        }

        let email = Email::parse(&cmd.email)?;
        let password = PlainPassword::parse(cmd.password)?;

        let password_hash = self.hasher.hash_password(password.into_inner()).await?;
        let user = self
            .repo
            .create_user_with_default_profile(email.as_str(), &password_hash)
            .await?;

        self.issue_session(&user, cmd.device, cmd.user_agent).await
    }

    pub async fn login(&self, cmd: LoginCommand) -> Result<AuthTokens, DomainError> {
        let email = Email::parse(&cmd.email)?;
        let user = self
            .repo
            .find_user_by_email(email.as_str())
            .await?
            .ok_or_else(|| DomainError::Unauthorized("invalid email or password".into()))?;

        if !user.is_active {
            return Err(DomainError::Forbidden("account disabled".into()));
        }

        let valid = self
            .hasher
            .verify_password(cmd.password, user.password_hash.clone())
            .await?;
        if !valid {
            return Err(DomainError::Unauthorized(
                "invalid email or password".into(),
            ));
        }

        self.issue_session(&user, cmd.device, cmd.user_agent).await
    }

    pub async fn refresh(&self, raw_refresh_token: &str) -> Result<AuthTokens, DomainError> {
        let trimmed = raw_refresh_token.trim();
        if trimmed.is_empty() {
            return Err(DomainError::Validation("refresh_token is required".into()));
        }

        let old_hash = self.tokens.hash_opaque_token(trimmed);
        let next_pair = self.tokens.generate_refresh_token();
        let new_expires_at = Utc::now() + Duration::days(self.policy.refresh_token_ttl_days);

        let rotated = self
            .repo
            .rotate_refresh_session(&old_hash, &next_pair.token_hash, new_expires_at)
            .await?;

        let access_token = self
            .tokens
            .mint_access_token(rotated.user.id, &rotated.user.email)?;

        Ok(AuthTokens {
            access_token,
            refresh_token: next_pair.raw_token,
            expires_in: self.tokens.access_token_ttl_secs(),
            user: UserProfileSummary::from(&rotated.user),
        })
    }

    pub async fn logout(&self, raw_refresh_token: &str) -> Result<(), DomainError> {
        let trimmed = raw_refresh_token.trim();
        if !trimmed.is_empty() {
            let hash = self.tokens.hash_opaque_token(trimmed);
            self.repo.revoke_refresh_token(&hash).await?;
        }
        Ok(())
    }

    pub async fn me(&self, user_id: Uuid) -> Result<UserProfileSummary, DomainError> {
        let user = self
            .repo
            .find_user_by_id(user_id)
            .await?
            .ok_or_else(|| DomainError::Unauthorized("user not found".into()))?;
        Ok(UserProfileSummary::from(&user))
    }

    pub async fn delete_account(&self, user_id: Uuid) -> Result<(), DomainError> {
        let deleted = self.repo.delete_user(user_id).await?;
        if !deleted {
            return Err(DomainError::NotFound("account not found".into()));
        }
        Ok(())
    }

    pub async fn list_sessions(&self, user_id: Uuid) -> Result<Vec<ActiveSession>, DomainError> {
        self.repo.list_active_sessions(user_id).await
    }

    async fn issue_session(
        &self,
        user: &User,
        device: DeviceMetadata,
        user_agent: Option<String>,
    ) -> Result<AuthTokens, DomainError> {
        let access_token = self.tokens.mint_access_token(user.id, &user.email)?;
        let refresh_pair = self.tokens.generate_refresh_token();
        let expires_at = Utc::now() + Duration::days(self.policy.refresh_token_ttl_days);

        self.repo
            .create_refresh_session(&NewRefreshSession {
                user_id: user.id,
                token_hash: refresh_pair.token_hash,
                family_id: Uuid::new_v4(),
                device,
                user_agent,
                expires_at,
            })
            .await?;

        Ok(AuthTokens {
            access_token,
            refresh_token: refresh_pair.raw_token,
            expires_in: self.tokens.access_token_ttl_secs(),
            user: UserProfileSummary::from(user),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::DateTime;

    use super::*;
    use crate::ports::{GeneratedTokenPair, RotatedSession};

    #[derive(Default)]
    struct InMemoryAuthRepo {
        users_by_id: Mutex<HashMap<Uuid, User>>,
        sessions: Mutex<HashMap<String, (Uuid, Uuid, bool)>>, // hash -> (user_id, family_id, revoked)
    }

    #[async_trait]
    impl AuthRepository for InMemoryAuthRepo {
        async fn create_user_with_default_profile(
            &self,
            email: &str,
            password_hash: &str,
        ) -> Result<User, DomainError> {
            let mut map = self.users_by_id.lock().unwrap();
            if map.values().any(|u| u.email == email) {
                return Err(DomainError::Conflict("duplicate email".into()));
            }
            let user = User {
                id: Uuid::new_v4(),
                email: email.to_string(),
                password_hash: password_hash.to_string(),
                is_active: true,
                created_at: Utc::now(),
            };
            map.insert(user.id, user.clone());
            Ok(user)
        }

        async fn find_user_by_email(&self, email: &str) -> Result<Option<User>, DomainError> {
            let map = self.users_by_id.lock().unwrap();
            Ok(map.values().find(|u| u.email == email).cloned())
        }

        async fn find_user_by_id(&self, user_id: Uuid) -> Result<Option<User>, DomainError> {
            let map = self.users_by_id.lock().unwrap();
            Ok(map.get(&user_id).cloned())
        }

        async fn delete_user(&self, user_id: Uuid) -> Result<bool, DomainError> {
            let mut map = self.users_by_id.lock().unwrap();
            Ok(map.remove(&user_id).is_some())
        }

        async fn create_refresh_session(
            &self,
            session: &NewRefreshSession,
        ) -> Result<Uuid, DomainError> {
            let mut map = self.sessions.lock().unwrap();
            map.insert(
                session.token_hash.clone(),
                (session.user_id, session.family_id, false),
            );
            Ok(Uuid::new_v4())
        }

        async fn rotate_refresh_session(
            &self,
            old_token_hash: &str,
            new_token_hash: &str,
            _new_expires_at: DateTime<Utc>,
        ) -> Result<RotatedSession, DomainError> {
            let (user_id, family_id) = {
                let mut map = self.sessions.lock().unwrap();
                let Some((user_id, family_id, revoked)) = map.get(old_token_hash).copied() else {
                    return Err(DomainError::Unauthorized("invalid refresh token".into()));
                };
                if revoked {
                    for entry in map.values_mut() {
                        if entry.1 == family_id {
                            entry.2 = true;
                        }
                    }
                    return Err(DomainError::Unauthorized("reuse detected".into()));
                }
                map.get_mut(old_token_hash).unwrap().2 = true;
                map.insert(new_token_hash.to_string(), (user_id, family_id, false));
                (user_id, family_id)
            };

            let user = self
                .find_user_by_id(user_id)
                .await?
                .ok_or_else(|| DomainError::Unauthorized("user not found".into()))?;
            Ok(RotatedSession { user, family_id })
        }

        async fn revoke_refresh_token(&self, token_hash: &str) -> Result<(), DomainError> {
            let mut map = self.sessions.lock().unwrap();
            if let Some(entry) = map.get_mut(token_hash) {
                entry.2 = true;
            }
            Ok(())
        }

        async fn list_active_sessions(
            &self,
            _user_id: Uuid,
        ) -> Result<Vec<ActiveSession>, DomainError> {
            Ok(vec![])
        }
    }

    struct FakeHasher;

    #[async_trait]
    impl PasswordHasher for FakeHasher {
        async fn hash_password(&self, password: String) -> Result<String, DomainError> {
            Ok(format!("hashed:{password}"))
        }

        async fn verify_password(
            &self,
            password: String,
            hash: String,
        ) -> Result<bool, DomainError> {
            Ok(hash == format!("hashed:{password}"))
        }
    }

    struct FakeTokenService {
        counter: Mutex<u64>,
    }

    impl FakeTokenService {
        fn new() -> Self {
            Self {
                counter: Mutex::new(0),
            }
        }
    }

    impl TokenService for FakeTokenService {
        fn access_token_ttl_secs(&self) -> u64 {
            900
        }

        fn mint_access_token(&self, user_id: Uuid, email: &str) -> Result<String, DomainError> {
            Ok(format!("jwt:{user_id}:{email}"))
        }

        fn verify_access_token(&self, _token: &str) -> Result<AuthenticatedIdentity, DomainError> {
            Err(DomainError::Unauthorized("unused".into()))
        }

        fn generate_refresh_token(&self) -> GeneratedTokenPair {
            let mut c = self.counter.lock().unwrap();
            *c += 1;
            let raw = format!("rt_{}", *c);
            GeneratedTokenPair {
                token_hash: format!("hash:{raw}"),
                raw_token: raw,
            }
        }

        fn hash_opaque_token(&self, raw: &str) -> String {
            format!("hash:{raw}")
        }

        fn generate_party_code(&self) -> String {
            unimplemented!()
        }
    }

    fn make_service(signup_enabled: bool) -> AuthService {
        AuthService::new(
            Arc::new(InMemoryAuthRepo::default()),
            Arc::new(FakeHasher),
            Arc::new(FakeTokenService::new()),
            AuthPolicy {
                signup_enabled,
                refresh_token_ttl_days: 30,
            },
        )
    }

    #[tokio::test]
    async fn signup_login_refresh_and_replay_detection() {
        let svc = make_service(true);

        let signed_up = svc
            .signup(SignupCommand {
                email: "Alice@Example.com".into(),
                password: "password123".into(),
                device: DeviceMetadata::default(),
                user_agent: None,
            })
            .await
            .unwrap();
        assert_eq!(signed_up.user.email, "alice@example.com");

        // Duplicate email fails with Conflict
        let dup = svc
            .signup(SignupCommand {
                email: "alice@example.com".into(),
                password: "password123".into(),
                device: DeviceMetadata::default(),
                user_agent: None,
            })
            .await;
        assert!(matches!(dup, Err(DomainError::Conflict(_))));

        // Wrong password fails with Unauthorized
        let bad_login = svc
            .login(LoginCommand {
                email: "alice@example.com".into(),
                password: "wrong-password".into(),
                device: DeviceMetadata::default(),
                user_agent: None,
            })
            .await;
        assert!(matches!(bad_login, Err(DomainError::Unauthorized(_))));

        let signed_in = svc
            .login(LoginCommand {
                email: "alice@example.com".into(),
                password: "password123".into(),
                device: DeviceMetadata::default(),
                user_agent: None,
            })
            .await
            .unwrap();
        assert_eq!(signed_in.user.id, signed_up.user.id);
        assert_ne!(signed_in.refresh_token, signed_up.refresh_token);

        // Valid refresh rotates token
        let rotated = svc.refresh(&signed_up.refresh_token).await.unwrap();
        assert_ne!(rotated.refresh_token, signed_up.refresh_token);

        // Replaying old token fails and revokes the family
        let replay = svc.refresh(&signed_up.refresh_token).await;
        assert!(matches!(replay, Err(DomainError::Unauthorized(_))));
        let after_replay = svc.refresh(&rotated.refresh_token).await;
        assert!(matches!(after_replay, Err(DomainError::Unauthorized(_))));
    }

    #[tokio::test]
    async fn signup_blocked_when_disabled() {
        let svc = make_service(false);
        let res = svc
            .signup(SignupCommand {
                email: "bob@example.com".into(),
                password: "password123".into(),
                device: DeviceMetadata::default(),
                user_agent: None,
            })
            .await;
        assert!(matches!(res, Err(DomainError::Forbidden(_))));
    }
}

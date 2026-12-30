mod realtime;

pub use realtime::{PartyHub, Subscription, VoiceHub};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nuvio_domain::auth::{
    ActiveSession, AuthenticatedIdentity, NewRefreshSession, TvLoginStatus, User,
};
use nuvio_domain::profile::ProfileWrite;
use nuvio_domain::DomainError;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct RotatedSession {
    pub user: User,
    pub family_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct GeneratedTokenPair {
    pub raw_token: String,
    pub token_hash: String,
}

/// Outbound persistence port for identity, sessions, and TV login flows.
#[async_trait]
pub trait AuthRepository: Send + Sync {
    async fn create_user_with_default_profile(
        &self,
        email: &str,
        password_hash: &str,
    ) -> Result<User, DomainError>;

    async fn find_user_by_email(&self, email: &str) -> Result<Option<User>, DomainError>;

    async fn find_user_by_id(&self, user_id: Uuid) -> Result<Option<User>, DomainError>;

    async fn delete_user(&self, user_id: Uuid) -> Result<bool, DomainError>;

    async fn create_refresh_session(
        &self,
        session: &NewRefreshSession,
    ) -> Result<Uuid, DomainError>;

    async fn rotate_refresh_session(
        &self,
        old_token_hash: &str,
        new_token_hash: &str,
        new_expires_at: DateTime<Utc>,
    ) -> Result<RotatedSession, DomainError>;

    async fn revoke_refresh_token(&self, token_hash: &str) -> Result<(), DomainError>;

    async fn list_active_sessions(&self, user_id: Uuid) -> Result<Vec<ActiveSession>, DomainError>;

    async fn create_tv_login_session(
        &self,
        code: &str,
        device_nonce: &str,
        device_name: Option<&str>,
        expires_at: DateTime<Utc>,
    ) -> Result<i32, DomainError>;

    async fn poll_tv_login_session(
        &self,
        code: &str,
        device_nonce: &str,
    ) -> Result<TvLoginStatus, DomainError>;

    async fn approve_tv_login_session(&self, code: &str, user_id: Uuid) -> Result<(), DomainError>;

    async fn consume_tv_login_session(
        &self,
        code: &str,
        device_nonce: &str,
    ) -> Result<User, DomainError>;
}

/// Outbound port for password/PIN hashing (e.g. Argon2id on blocking threads).
#[async_trait]
pub trait PasswordHasher: Send + Sync {
    async fn hash_password(&self, password: String) -> Result<String, DomainError>;
    async fn verify_password(&self, password: String, hash: String) -> Result<bool, DomainError>;
}

/// Outbound port for JWT issuance/verification and opaque token generation.
pub trait TokenService: Send + Sync {
    fn access_token_ttl_secs(&self) -> u64;
    fn mint_access_token(&self, user_id: Uuid, email: &str) -> Result<String, DomainError>;
    fn verify_access_token(&self, token: &str) -> Result<AuthenticatedIdentity, DomainError>;
    fn generate_refresh_token(&self) -> GeneratedTokenPair;
    fn hash_opaque_token(&self, raw: &str) -> String;
    fn generate_tv_login_code(&self) -> String;
    fn generate_device_nonce(&self) -> String;
}

/// Outbound port for checking backing datastore liveness.
#[async_trait]
pub trait HealthChecker: Send + Sync {
    async fn ping(&self) -> Result<(), DomainError>;
}

/// Outbound persistence port for user profiles, PIN state, and avatar catalog.
#[async_trait]
pub trait ProfileRepository: Send + Sync {
    async fn list_profiles(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<nuvio_domain::profile::Profile>, DomainError>;

    async fn get_profile(
        &self,
        user_id: Uuid,
        profile_index: i32,
    ) -> Result<Option<nuvio_domain::profile::Profile>, DomainError>;

    async fn upsert_profiles(
        &self,
        user_id: Uuid,
        profiles: &[nuvio_domain::profile::UpsertProfileInput],
    ) -> Result<Vec<nuvio_domain::profile::Profile>, DomainError>;

    async fn delete_profile_and_scoped_data(
        &self,
        user_id: Uuid,
        profile_index: i32,
    ) -> Result<bool, DomainError>;

    async fn set_profile_pin(
        &self,
        user_id: Uuid,
        profile_index: i32,
        pin_hash: Option<&str>,
    ) -> Result<bool, DomainError>;

    async fn set_profile_avatar_url(
        &self,
        user_id: Uuid,
        profile_index: i32,
        avatar_url: &str,
    ) -> Result<bool, DomainError>;

    async fn record_pin_failure(
        &self,
        user_id: Uuid,
        profile_index: i32,
        failed_attempts: i32,
        locked_until: Option<DateTime<Utc>>,
    ) -> Result<(), DomainError>;

    async fn reset_pin_failures(
        &self,
        user_id: Uuid,
        profile_index: i32,
    ) -> Result<(), DomainError>;

    async fn list_avatar_catalog(
        &self,
    ) -> Result<Vec<nuvio_domain::profile::AvatarCatalogEntry>, DomainError>;
}

/// Outbound port for binary asset storage (local disk or S3/R2).
#[async_trait]
pub trait ObjectStorage: Send + Sync {
    async fn put_object(
        &self,
        bucket: nuvio_domain::storage::StorageBucket,
        key: &nuvio_domain::storage::ObjectKey,
        bytes: Vec<u8>,
        content_type: &str,
    ) -> Result<String, DomainError>;

    async fn get_object(
        &self,
        bucket: nuvio_domain::storage::StorageBucket,
        key: &nuvio_domain::storage::ObjectKey,
    ) -> Result<Option<nuvio_domain::storage::StoredObject>, DomainError>;

    async fn delete_object(
        &self,
        bucket: nuvio_domain::storage::StorageBucket,
        key: &nuvio_domain::storage::ObjectKey,
    ) -> Result<(), DomainError>;
}

/// Outbound persistence port for bulk/delta synchronization.
#[async_trait]
pub trait SyncRepository: Send + Sync {
    async fn get_sync_overview(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<nuvio_domain::sync::ProfileSyncCursor>, DomainError>;

    async fn upsert_watch_progress_batch(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        entries: &[nuvio_domain::sync::WatchProgressEntry],
    ) -> Result<nuvio_domain::sync::SyncPushResult, DomainError>;

    async fn delete_watch_progress(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        progress_key: &str,
    ) -> Result<Option<i64>, DomainError>;

    async fn list_watch_progress_snapshot(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<(Vec<nuvio_domain::sync::WatchProgressEntry>, i64), DomainError>;

    async fn pull_watch_progress_deltas(
        &self,
        user_id: Uuid,
        profile_id: i32,
        since_event_id: i64,
        limit: i64,
    ) -> Result<nuvio_domain::sync::DeltaPage<nuvio_domain::sync::WatchProgressDelta>, DomainError>;

    async fn upsert_library_items_batch(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        items: &[nuvio_domain::sync::LibraryItem],
    ) -> Result<nuvio_domain::sync::SyncPushResult, DomainError>;

    async fn delete_library_item(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        content_id: &str,
    ) -> Result<Option<i64>, DomainError>;

    async fn list_library_snapshot(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<(Vec<nuvio_domain::sync::LibraryItem>, i64), DomainError>;

    async fn pull_library_deltas(
        &self,
        user_id: Uuid,
        profile_id: i32,
        since_event_id: i64,
        limit: i64,
    ) -> Result<nuvio_domain::sync::DeltaPage<nuvio_domain::sync::LibraryItemDelta>, DomainError>;

    async fn apply_watched_items_batch(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        operation: nuvio_domain::sync::DeltaOperation,
        items: &[nuvio_domain::sync::WatchedItem],
    ) -> Result<nuvio_domain::sync::SyncPushResult, DomainError>;

    async fn list_watched_snapshot(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<(Vec<nuvio_domain::sync::WatchedItem>, i64), DomainError>;

    async fn pull_watched_deltas(
        &self,
        user_id: Uuid,
        profile_id: i32,
        since_event_id: i64,
        limit: i64,
    ) -> Result<nuvio_domain::sync::DeltaPage<nuvio_domain::sync::WatchedItemDelta>, DomainError>;

    async fn list_addons(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<nuvio_domain::sync::AddonEntry>, DomainError>;

    async fn replace_addons(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        addons: &[nuvio_domain::sync::AddonEntry],
    ) -> Result<usize, DomainError>;

    async fn list_plugins(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<nuvio_domain::sync::PluginEntry>, DomainError>;

    async fn replace_plugins(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        plugins: &[nuvio_domain::sync::PluginEntry],
    ) -> Result<usize, DomainError>;
}

/// The revision is opaque to the application and covers the entire stored document.
pub struct SettingsBlob {
    pub json: String,
    pub revision: String,
}

/// Outbound persistence port for tracker tokens, tracker settings, tracker TV login,
/// and opaque per-profile JSON settings documents (settings_blobs, home_catalog,
/// collections, media_servers).
#[async_trait]
pub trait TrackerAndSettingsRepository: Send + Sync {
    async fn list_tracker_tokens(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<nuvio_domain::tracker::TrackerTokenRecord>, DomainError>;

    async fn upsert_tracker_token(
        &self,
        user_id: Uuid,
        profile_id: i32,
        input: &nuvio_domain::tracker::UpsertTrackerTokenInput,
    ) -> Result<(), DomainError>;

    async fn delete_tracker_token(
        &self,
        user_id: Uuid,
        profile_id: i32,
        tracker: nuvio_domain::tracker::TrackerKind,
    ) -> Result<(), DomainError>;

    async fn list_tracker_settings(
        &self,
        user_id: Uuid,
        profile_id: i32,
    ) -> Result<Vec<nuvio_domain::tracker::TrackerSettings>, DomainError>;

    async fn upsert_tracker_settings(
        &self,
        user_id: Uuid,
        profile_id: i32,
        tracker: nuvio_domain::tracker::TrackerKind,
        enabled_statuses: &[String],
        row_order: &[String],
        send_progress: bool,
    ) -> Result<(), DomainError>;

    async fn find_tracker_tv_session(
        &self,
        code: &str,
        tracker: nuvio_domain::tracker::TrackerKind,
    ) -> Result<Option<nuvio_domain::tracker::TrackerTvLoginSession>, DomainError>;

    async fn delete_expired_tracker_tv_session(
        &self,
        code: &str,
        owner_user_id: Uuid,
    ) -> Result<(), DomainError>;

    #[allow(clippy::too_many_arguments)]
    async fn mark_tracker_tv_session_ready(
        &self,
        code: &str,
        tracker: nuvio_domain::tracker::TrackerKind,
        owner_user_id: Uuid,
        access_token: &str,
        refresh_token: Option<&str>,
        expires_in: Option<i32>,
        tracker_user_id: Option<&str>,
        username: Option<&str>,
    ) -> Result<bool, DomainError>;

    async fn get_settings_blob(
        &self,
        user_id: Uuid,
        profile_id: i32,
        platform: &str,
    ) -> Result<SettingsBlob, DomainError>;

    /// Check the optional revision in the same transaction that writes the replacement.
    async fn upsert_settings_blob(
        &self,
        user_id: Uuid,
        profile: ProfileWrite,
        platform: &str,
        settings_json: &str,
        expected_revision: Option<&str>,
    ) -> Result<(), DomainError>;
}

/// Outbound port for periodic background housekeeping.
#[async_trait]
pub trait MaintenanceRepository: Send + Sync {
    async fn run_cleanup_cycle(
        &self,
    ) -> Result<nuvio_domain::tracker::MaintenanceReport, DomainError>;
}

/// An HTTP update identifies a device. A room socket is bound to a specific member.
#[derive(Clone, Copy)]
pub enum PartyController<'a> {
    Device(&'a str),
    Member(Uuid),
}

/// Reconcile only the requested room on live requests. Maintenance handles abandoned rooms.
pub enum PartyScope<'a> {
    Room(Uuid),
    Code(&'a str),
    Maintenance,
}

pub struct ExpiredSeats {
    pub party_id: Uuid,
    pub members: Vec<Uuid>,
    /// No host remains when the room closed.
    pub host_member_id: Option<Uuid>,
}

/// Outbound persistence port for Watch Party rooms, members, and chat messages.
#[async_trait]
pub trait PartyRepository: Send + Sync {
    async fn expire_idle_members(
        &self,
        scope: PartyScope<'_>,
    ) -> Result<Vec<ExpiredSeats>, DomainError>;

    async fn chat_device(
        &self,
        party: Uuid,
        user: Uuid,
        device: &str,
    ) -> Result<String, DomainError>;
    async fn owns_device(&self, party: Uuid, user: Uuid, device: &str)
        -> Result<bool, DomainError>;
    /// Active membership and the current playback permissions for this socket.
    async fn socket_permissions(
        &self,
        party: Uuid,
        user: Uuid,
        member: Uuid,
    ) -> Result<Option<nuvio_domain::party::SocketPermissions>, DomainError>;

    #[allow(clippy::too_many_arguments)]
    async fn create_party(
        &self,
        code: &str,
        host_user_id: Uuid,
        identity: &nuvio_domain::party::PartyIdentity,
        media_json: &str,
        playback_json: Option<&str>,
        max_members: i32,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn join_party(
        &self,
        code: &str,
        user_id: Uuid,
        identity: &nuvio_domain::party::PartyIdentity,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn link_profile(
        &self,
        user_id: Uuid,
        device_id: &str,
        profile_index: i32,
        member_id: Option<Uuid>,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn preview_party(
        &self,
        code: &str,
    ) -> Result<nuvio_domain::party::PartyPreview, DomainError>;

    async fn heartbeat(
        &self,
        party_id: Uuid,
        device_id: &str,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn update_party(
        &self,
        party_id: Uuid,
        user_id: Uuid,
        controller: PartyController<'_>,
        media_json: Option<&str>,
        playback_json: Option<&str>,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn leave_party(
        &self,
        party_id: Uuid,
        device_id: &str,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn end_party(
        &self,
        party_id: Uuid,
        device_id: &str,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn set_host_only(
        &self,
        party_id: Uuid,
        device_id: &str,
        host_only: bool,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn transfer_host(
        &self,
        party_id: Uuid,
        device_id: &str,
        target_member_id: Uuid,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn remove_member(
        &self,
        party_id: Uuid,
        device_id: &str,
        target_member_id: Uuid,
    ) -> Result<nuvio_domain::party::PartySnapshot, DomainError>;

    async fn send_message(
        &self,
        party_id: Uuid,
        device_id: &str,
        body: &str,
        client_id: Option<&str>,
        sent_at_ms: i64,
    ) -> Result<nuvio_domain::party::PartyChatSendResult, DomainError>;

    async fn list_messages(
        &self,
        party_id: Uuid,
        device_id: &str,
        after_id: Option<i64>,
        limit: i64,
    ) -> Result<nuvio_domain::party::PartyChatHistory, DomainError>;
}

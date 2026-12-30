use chrono::{DateTime, Utc};
use nuvio_domain::auth::{
    ActiveSession, AuthTokens, DeviceMetadata, TvLoginChallenge, TvLoginStatus, UserProfileSummary,
};
use nuvio_domain::discovery::DiscoveryInfo;
use nuvio_domain::health::HealthStatus;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthResponseDto {
    pub status: &'static str,
    pub database: &'static str,
    pub latency_ms: u64,
    pub timestamp: DateTime<Utc>,
}

impl From<HealthStatus> for HealthResponseDto {
    fn from(h: HealthStatus) -> Self {
        Self {
            status: h.status,
            database: h.database,
            latency_ms: h.latency_ms,
            timestamp: h.timestamp,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscoveryCapabilitiesDto {
    pub email_password_auth: bool,
    pub tv_login: bool,
    pub signup_enabled: bool,
    pub watch_party: bool,
    pub voice_chat: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscoveryDocumentDto {
    pub version: u32,
    pub service: &'static str,
    pub api_version: &'static str,
    pub self_hosted: bool,
    pub backend_url: String,
    pub capabilities: DiscoveryCapabilitiesDto,
}

impl From<DiscoveryInfo> for DiscoveryDocumentDto {
    fn from(d: DiscoveryInfo) -> Self {
        Self {
            version: d.version,
            service: d.service,
            api_version: d.api_version,
            self_hosted: d.self_hosted,
            backend_url: d.backend_url,
            capabilities: DiscoveryCapabilitiesDto {
                email_password_auth: d.capabilities.email_password_auth,
                tv_login: d.capabilities.tv_login,
                signup_enabled: d.capabilities.signup_enabled,
                watch_party: d.capabilities.watch_party,
                voice_chat: d.capabilities.voice_chat,
            },
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, ToSchema)]
pub struct DeviceMetadataDto {
    pub client_name: Option<String>,
    pub client_version: Option<String>,
    pub platform: Option<String>,
    pub device_name: Option<String>,
    pub installation_id: Option<String>,
}

impl From<DeviceMetadataDto> for DeviceMetadata {
    fn from(d: DeviceMetadataDto) -> Self {
        Self {
            client_name: d.client_name,
            client_version: d.client_version,
            platform: d.platform,
            device_name: d.device_name,
            installation_id: d.installation_id,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct SignupRequestDto {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub device: Option<DeviceMetadataDto>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct LoginRequestDto {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub device: Option<DeviceMetadataDto>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct RefreshRequestDto {
    pub refresh_token: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct LogoutRequestDto {
    pub refresh_token: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UserInfoDto {
    pub id: Uuid,
    pub email: String,
    pub created_at: DateTime<Utc>,
}

impl From<UserProfileSummary> for UserInfoDto {
    fn from(u: UserProfileSummary) -> Self {
        Self {
            id: u.id,
            email: u.email,
            created_at: u.created_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AuthTokenResponseDto {
    pub access_token: String,
    pub refresh_token: String,
    pub token_type: &'static str,
    pub expires_in: u64,
    pub user: UserInfoDto,
}

impl From<AuthTokens> for AuthTokenResponseDto {
    fn from(t: AuthTokens) -> Self {
        Self {
            access_token: t.access_token,
            refresh_token: t.refresh_token,
            token_type: "Bearer",
            expires_in: t.expires_in,
            user: t.user.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionInfoDto {
    pub session_id: Uuid,
    pub client_name: Option<String>,
    pub client_version: Option<String>,
    pub platform: Option<String>,
    pub device_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_active_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl From<ActiveSession> for SessionInfoDto {
    fn from(s: ActiveSession) -> Self {
        Self {
            session_id: s.session_id,
            client_name: s.client_name,
            client_version: s.client_version,
            platform: s.platform,
            device_name: s.device_name,
            created_at: s.created_at,
            last_active_at: s.last_active_at,
            expires_at: s.expires_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct StartTvLoginRequestDto {
    pub device_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StartTvLoginResponseDto {
    pub code: String,
    pub device_nonce: String,
    pub poll_interval_seconds: i32,
    pub expires_at: DateTime<Utc>,
}

impl From<TvLoginChallenge> for StartTvLoginResponseDto {
    fn from(c: TvLoginChallenge) -> Self {
        Self {
            code: c.code,
            device_nonce: c.device_nonce,
            poll_interval_seconds: c.poll_interval_seconds,
            expires_at: c.expires_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ApproveTvLoginRequestDto {
    pub code: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ExchangeTvLoginRequestDto {
    pub code: String,
    pub device_nonce: String,
    #[serde(default)]
    pub device: Option<DeviceMetadataDto>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PollTvLoginResponseDto {
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub poll_interval_seconds: i32,
}

impl From<TvLoginStatus> for PollTvLoginResponseDto {
    fn from(s: TvLoginStatus) -> Self {
        Self {
            status: s.status,
            expires_at: s.expires_at,
            poll_interval_seconds: s.poll_interval_seconds,
        }
    }
}

// ============================================================================
// Profiles & Storage DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProfileDto {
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

impl From<nuvio_domain::profile::ProfileSummary> for ProfileDto {
    fn from(p: nuvio_domain::profile::ProfileSummary) -> Self {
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

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertProfileItemDto {
    pub profile_index: i32,
    #[serde(default)]
    pub name: String,
    pub avatar_color_hex: Option<String>,
    pub avatar_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub avatar_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub profile_background_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub profile_background_url: Option<Option<String>>,
    #[serde(default)]
    pub uses_primary_addons: bool,
    #[serde(default)]
    pub uses_primary_plugins: bool,
}

fn deserialize_optional_nullable<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertProfilesRequestDto {
    pub profiles: Vec<UpsertProfileItemDto>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct SetPinRequestDto {
    pub current_pin: Option<String>,
    pub new_pin: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct VerifyPinRequestDto {
    pub pin: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VerifyPinResponseDto {
    pub unlocked: bool,
    pub retry_after_seconds: i64,
}

impl From<nuvio_domain::profile::PinVerificationOutcome> for VerifyPinResponseDto {
    fn from(o: nuvio_domain::profile::PinVerificationOutcome) -> Self {
        Self {
            unlocked: o.unlocked,
            retry_after_seconds: o.retry_after_seconds,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ClearPinRequestDto {
    pub current_pin: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ResetPinWithPasswordRequestDto {
    pub account_password: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AvatarCatalogEntryDto {
    pub id: String,
    pub display_name: String,
    pub storage_path: String,
    pub category: String,
    pub sort_order: i32,
    pub bg_color: Option<String>,
}

impl From<nuvio_domain::profile::AvatarCatalogEntry> for AvatarCatalogEntryDto {
    fn from(e: nuvio_domain::profile::AvatarCatalogEntry) -> Self {
        Self {
            id: e.id,
            display_name: e.display_name,
            storage_path: e.storage_path,
            category: e.category,
            sort_order: e.sort_order,
            bg_color: e.bg_color,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UploadedAssetDto {
    pub url: String,
    pub etag: String,
}

impl From<nuvio_application::UploadedAsset> for UploadedAssetDto {
    fn from(a: nuvio_application::UploadedAsset) -> Self {
        Self {
            url: a.url,
            etag: a.etag,
        }
    }
}

// ============================================================================
// Sync Engine DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProfileSyncCursorDto {
    pub profile_index: i32,
    pub library_event_id: i64,
    pub watch_progress_event_id: i64,
    pub watched_items_event_id: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SyncOverviewDto {
    pub profiles: Vec<ProfileSyncCursorDto>,
    pub server_time: DateTime<Utc>,
}

impl From<nuvio_domain::sync::SyncOverview> for SyncOverviewDto {
    fn from(o: nuvio_domain::sync::SyncOverview) -> Self {
        Self {
            profiles: o
                .profiles
                .into_iter()
                .map(|p| ProfileSyncCursorDto {
                    profile_index: p.profile_index,
                    library_event_id: p.library_event_id,
                    watch_progress_event_id: p.watch_progress_event_id,
                    watched_items_event_id: p.watched_items_event_id,
                })
                .collect(),
            server_time: o.server_time,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct WatchProgressEntryDto {
    #[serde(default)]
    pub progress_key: String,
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub duration: i64,
    #[serde(default)]
    pub last_watched: i64,
}

impl From<WatchProgressEntryDto> for nuvio_domain::sync::WatchProgressEntry {
    fn from(d: WatchProgressEntryDto) -> Self {
        Self {
            progress_key: d.progress_key,
            content_id: d.content_id,
            content_type: d.content_type,
            video_id: d.video_id,
            season: d.season,
            episode: d.episode,
            position: d.position,
            duration: d.duration,
            last_watched: d.last_watched,
        }
    }
}

impl From<nuvio_domain::sync::WatchProgressEntry> for WatchProgressEntryDto {
    fn from(e: nuvio_domain::sync::WatchProgressEntry) -> Self {
        Self {
            progress_key: e.progress_key,
            content_id: e.content_id,
            content_type: e.content_type,
            video_id: e.video_id,
            season: e.season,
            episode: e.episode,
            position: e.position,
            duration: e.duration,
            last_watched: e.last_watched,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PushWatchProgressRequestDto {
    pub entries: Vec<WatchProgressEntryDto>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SyncPushResponseDto {
    pub applied: usize,
    pub latest_event_id: i64,
}

impl From<nuvio_domain::sync::SyncPushResult> for SyncPushResponseDto {
    fn from(r: nuvio_domain::sync::SyncPushResult) -> Self {
        Self {
            applied: r.applied,
            latest_event_id: r.latest_event_id,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WatchProgressDeltaDto {
    pub event_id: i64,
    pub operation: &'static str,
    pub entry: WatchProgressEntryDto,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WatchProgressSnapshotDto {
    pub entries: Vec<WatchProgressEntryDto>,
    pub cursor: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WatchProgressDeltaPageDto {
    pub events: Vec<WatchProgressDeltaDto>,
    pub next_cursor: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct WatchedItemDto {
    pub content_id: String,
    pub content_type: String,
    #[serde(default)]
    pub title: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub watched_at: i64,
}

impl From<WatchedItemDto> for nuvio_domain::sync::WatchedItem {
    fn from(d: WatchedItemDto) -> Self {
        Self {
            content_id: d.content_id,
            content_type: d.content_type,
            title: d.title,
            season: d.season,
            episode: d.episode,
            watched_at: d.watched_at,
        }
    }
}

impl From<nuvio_domain::sync::WatchedItem> for WatchedItemDto {
    fn from(i: nuvio_domain::sync::WatchedItem) -> Self {
        Self {
            content_id: i.content_id,
            content_type: i.content_type,
            title: i.title,
            season: i.season,
            episode: i.episode,
            watched_at: i.watched_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PushWatchedRequestDto {
    pub items: Vec<WatchedItemDto>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WatchedDeltaDto {
    pub event_id: i64,
    pub operation: &'static str,
    pub item: WatchedItemDto,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WatchedSnapshotDto {
    pub items: Vec<WatchedItemDto>,
    pub cursor: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WatchedDeltaPageDto {
    pub events: Vec<WatchedDeltaDto>,
    pub next_cursor: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct LibraryItemDto {
    pub content_id: String,
    pub content_type: String,
    #[serde(default)]
    pub name: String,
    pub poster: Option<String>,
    #[serde(default = "default_poster_shape")]
    pub poster_shape: String,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub description: Option<String>,
    pub release_info: Option<String>,
    pub imdb_rating: Option<f32>,
    #[serde(default)]
    pub genres: Vec<String>,
    pub addon_base_url: Option<String>,
    #[serde(default)]
    pub added_at: i64,
    pub status: Option<String>,
    #[serde(default)]
    pub status_updated_at: i64,
}

fn default_poster_shape() -> String {
    "POSTER".to_string()
}

impl From<LibraryItemDto> for nuvio_domain::sync::LibraryItem {
    fn from(d: LibraryItemDto) -> Self {
        Self {
            content_id: d.content_id,
            content_type: d.content_type,
            name: d.name,
            poster: d.poster,
            poster_shape: d.poster_shape,
            background: d.background,
            logo: d.logo,
            description: d.description,
            release_info: d.release_info,
            imdb_rating: d.imdb_rating,
            genres: d.genres,
            addon_base_url: d.addon_base_url,
            added_at: d.added_at,
            status: d.status,
            status_updated_at: d.status_updated_at,
        }
    }
}

impl From<nuvio_domain::sync::LibraryItem> for LibraryItemDto {
    fn from(i: nuvio_domain::sync::LibraryItem) -> Self {
        Self {
            content_id: i.content_id,
            content_type: i.content_type,
            name: i.name,
            poster: i.poster,
            poster_shape: i.poster_shape,
            background: i.background,
            logo: i.logo,
            description: i.description,
            release_info: i.release_info,
            imdb_rating: i.imdb_rating,
            genres: i.genres,
            addon_base_url: i.addon_base_url,
            added_at: i.added_at,
            status: i.status,
            status_updated_at: i.status_updated_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PushLibraryRequestDto {
    pub items: Vec<LibraryItemDto>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LibraryDeltaDto {
    pub event_id: i64,
    pub operation: &'static str,
    pub item: LibraryItemDto,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LibrarySnapshotDto {
    pub items: Vec<LibraryItemDto>,
    pub cursor: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LibraryDeltaPageDto {
    pub events: Vec<LibraryDeltaDto>,
    pub next_cursor: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct AddonEntryDto {
    pub url: String,
    pub name: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub sort_order: i32,
}

fn default_true() -> bool {
    true
}

impl From<AddonEntryDto> for nuvio_domain::sync::AddonEntry {
    fn from(d: AddonEntryDto) -> Self {
        Self {
            url: d.url,
            name: d.name,
            enabled: d.enabled,
            sort_order: d.sort_order,
        }
    }
}

impl From<nuvio_domain::sync::AddonEntry> for AddonEntryDto {
    fn from(a: nuvio_domain::sync::AddonEntry) -> Self {
        Self {
            url: a.url,
            name: a.name,
            enabled: a.enabled,
            sort_order: a.sort_order,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ReplaceAddonsRequestDto {
    pub addons: Vec<AddonEntryDto>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct PluginEntryDto {
    pub url: String,
    pub name: Option<String>,
    pub repo_type: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub sort_order: i32,
}

impl From<PluginEntryDto> for nuvio_domain::sync::PluginEntry {
    fn from(d: PluginEntryDto) -> Self {
        Self {
            url: d.url,
            name: d.name,
            repo_type: d.repo_type,
            enabled: d.enabled,
            sort_order: d.sort_order,
        }
    }
}

impl From<nuvio_domain::sync::PluginEntry> for PluginEntryDto {
    fn from(p: nuvio_domain::sync::PluginEntry) -> Self {
        Self {
            url: p.url,
            name: p.name,
            repo_type: p.repo_type,
            enabled: p.enabled,
            sort_order: p.sort_order,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ReplacePluginsRequestDto {
    pub plugins: Vec<PluginEntryDto>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReplaceCountResponseDto {
    pub count: usize,
}

// ============================================================================
// Trackers & Settings DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TrackerTokenDto {
    pub tracker: &'static str,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub tracker_user_id: Option<String>,
    pub tracker_username: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl From<nuvio_domain::tracker::TrackerTokenRecord> for TrackerTokenDto {
    fn from(r: nuvio_domain::tracker::TrackerTokenRecord) -> Self {
        Self {
            tracker: r.tracker.as_str(),
            access_token: r.access_token,
            refresh_token: r.refresh_token,
            expires_at: r.expires_at,
            tracker_user_id: r.tracker_user_id,
            tracker_username: r.tracker_username,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertTrackerTokenRequestDto {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in_seconds: Option<i64>,
    pub tracker_user_id: Option<String>,
    pub tracker_username: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TrackerSettingsDto {
    pub tracker: &'static str,
    pub enabled_statuses: Vec<String>,
    pub row_order: Vec<String>,
    pub send_progress: bool,
    pub updated_at: DateTime<Utc>,
}

impl From<nuvio_domain::tracker::TrackerSettings> for TrackerSettingsDto {
    fn from(s: nuvio_domain::tracker::TrackerSettings) -> Self {
        Self {
            tracker: s.tracker.as_str(),
            enabled_statuses: s.enabled_statuses,
            row_order: s.row_order,
            send_progress: s.send_progress,
            updated_at: s.updated_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertTrackerSettingsRequestDto {
    #[serde(default)]
    pub enabled_statuses: Vec<String>,
    #[serde(default)]
    pub row_order: Vec<String>,
    #[serde(default = "default_true")]
    pub send_progress: bool,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct TrackerTvLoginExchangeRequestDto {
    pub code: String,
    pub tracker: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i32>,
    pub tracker_user_id: Option<String>,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SettingsBlobDto {
    pub settings: serde_json::Value,
}

// ============================================================================
// Watch Party DTOs (wire-compatible with nuvio-windows PartyModels.kt)
// ============================================================================

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct PartyIdentityDto {
    pub device_id: String,
    #[serde(default)]
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub avatar_color: Option<String>,
    pub profile_index: Option<i32>,
}

impl From<PartyIdentityDto> for nuvio_domain::party::PartyIdentity {
    fn from(d: PartyIdentityDto) -> Self {
        Self {
            device_id: d.device_id,
            display_name: d.display_name,
            avatar_url: d.avatar_url,
            avatar_color: d.avatar_color,
            profile_index: d.profile_index,
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyCreateRequestDto {
    pub identity: PartyIdentityDto,
    pub media: serde_json::Value,
    pub playback: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyJoinRequestDto {
    pub code: String,
    pub identity: PartyIdentityDto,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyLinkProfileRequestDto {
    pub device_id: String,
    pub profile_index: i32,
    pub member_id: Option<Uuid>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyDeviceRequestDto {
    pub device_id: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyUpdateRequestDto {
    pub device_id: String,
    pub media: Option<serde_json::Value>,
    pub playback: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyHostOnlyRequestDto {
    pub device_id: String,
    pub host_only: bool,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyTransferHostRequestDto {
    pub device_id: String,
    pub member_id: Uuid,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartyRemoveMemberRequestDto {
    pub device_id: String,
    pub member_id: Uuid,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PartySendMessageRequestDto {
    pub device_id: String,
    pub body: String,
    pub client_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PartyMemberDto {
    pub id: Uuid,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub avatar_color: Option<String>,
}

impl From<nuvio_domain::party::PartyMember> for PartyMemberDto {
    fn from(m: nuvio_domain::party::PartyMember) -> Self {
        Self {
            id: m.id,
            display_name: m.display_name,
            avatar_url: m.avatar_url,
            avatar_color: m.avatar_color,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PartyInfoDto {
    pub id: Uuid,
    pub code: String,
    pub host_member_id: Option<Uuid>,
    pub host_only: bool,
    pub media: serde_json::Value,
    pub playback: Option<serde_json::Value>,
    pub max_members: i32,
}

impl From<nuvio_domain::party::PartyRoom> for PartyInfoDto {
    fn from(p: nuvio_domain::party::PartyRoom) -> Self {
        let media = serde_json::from_str(&p.media_json).unwrap_or_else(|_| serde_json::json!({}));
        let playback = p
            .playback_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        Self {
            id: p.id,
            code: p.code,
            host_member_id: p.host_member_id,
            host_only: p.host_only,
            media,
            playback,
            max_members: p.max_members,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PartySnapshotDto {
    pub party: Option<PartyInfoDto>,
    pub members: Vec<PartyMemberDto>,
    pub member_id: Option<Uuid>,
    pub server_time_ms: i64,
    pub error: Option<String>,
    pub ok: Option<bool>,
}

impl From<nuvio_domain::party::PartySnapshot> for PartySnapshotDto {
    fn from(s: nuvio_domain::party::PartySnapshot) -> Self {
        Self {
            party: s.party.map(Into::into),
            members: s.members.into_iter().map(Into::into).collect(),
            member_id: s.member_id,
            server_time_ms: s.server_time_ms,
            error: s.error,
            ok: s.ok,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PartyPreviewDto {
    pub media: Option<serde_json::Value>,
    pub host: Option<PartyMemberDto>,
    pub members: usize,
    pub participants: Vec<PartyMemberDto>,
    pub max_members: i32,
    pub error: Option<String>,
}

impl From<nuvio_domain::party::PartyPreview> for PartyPreviewDto {
    fn from(p: nuvio_domain::party::PartyPreview) -> Self {
        Self {
            media: p
                .media_json
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok()),
            host: p.host.map(Into::into),
            members: p.participants.len(),
            participants: p.participants.into_iter().map(Into::into).collect(),
            max_members: p.max_members,
            error: p.error,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PartyChatMessageDto {
    pub id: i64,
    pub member_id: Uuid,
    pub name: String,
    pub avatar_url: Option<String>,
    pub avatar_color: Option<String>,
    pub body: String,
    pub client_id: Option<String>,
    pub sent_at: i64,
    pub mine: bool,
}

impl From<nuvio_domain::party::PartyChatMessage> for PartyChatMessageDto {
    fn from(m: nuvio_domain::party::PartyChatMessage) -> Self {
        Self {
            id: m.id,
            member_id: m.member_id,
            name: m.name,
            avatar_url: m.avatar_url,
            avatar_color: m.avatar_color,
            body: m.body,
            client_id: m.client_id,
            sent_at: m.sent_at,
            mine: m.mine,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PartyChatSendResultDto {
    pub message: Option<PartyChatMessageDto>,
    pub error: Option<String>,
}

impl From<nuvio_domain::party::PartyChatSendResult> for PartyChatSendResultDto {
    fn from(r: nuvio_domain::party::PartyChatSendResult) -> Self {
        Self {
            message: r.message.map(Into::into),
            error: r.error,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PartyChatHistoryDto {
    pub messages: Vec<PartyChatMessageDto>,
    pub error: Option<String>,
}

impl From<nuvio_domain::party::PartyChatHistory> for PartyChatHistoryDto {
    fn from(h: nuvio_domain::party::PartyChatHistory) -> Self {
        Self {
            messages: h.messages.into_iter().map(Into::into).collect(),
            error: h.error,
        }
    }
}

// ============================================================================
// Voice Chat DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VoiceParticipantDto {
    pub member_id: Uuid,
    pub display_name: String,
    pub muted: bool,
    pub deafened: bool,
    pub speaking: bool,
}

impl From<nuvio_domain::voice::VoiceParticipant> for VoiceParticipantDto {
    fn from(p: nuvio_domain::voice::VoiceParticipant) -> Self {
        Self {
            member_id: p.member_id,
            display_name: p.display_name,
            muted: p.muted,
            deafened: p.deafened,
            speaking: p.speaking,
        }
    }
}

#[cfg(test)]
mod party_tests {
    use super::*;
    use nuvio_domain::party::{PartyMember, PartyPreview};

    #[test]
    fn preview_retains_numeric_members_alongside_the_public_roster() {
        let host = PartyMember {
            id: Uuid::nil(),
            display_name: "Alex".into(),
            avatar_url: Some("https://private.invalid/avatar".into()),
            avatar_color: Some("#113355".into()),
        }
        .for_preview();
        let json = serde_json::to_value(PartyPreviewDto::from(PartyPreview {
            media_json: Some("{}".into()),
            host: Some(host.clone()),
            participants: vec![host],
            max_members: 8,
            error: None,
        }))
        .unwrap();
        assert_eq!(json["members"], 1);
        assert_eq!(json["participants"][0], json["host"]);
        assert_eq!(json["host"]["avatar_color"], "#113355");
        assert!(json["host"]["avatar_url"].is_null());
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;

    #[test]
    fn library_logo_round_trips_but_remains_optional_for_older_clients() {
        let raw = serde_json::json!({"content_id":"tt123", "content_type":"movie"});
        let mut dto: LibraryItemDto = serde_json::from_value(raw).unwrap();
        assert!(dto.logo.is_none());
        dto.logo = Some("https://example.invalid/logo.png".into());
        let item: nuvio_domain::sync::LibraryItem = dto.into();
        let json = serde_json::to_value(LibraryItemDto::from(item)).unwrap();
        assert_eq!(json["logo"], "https://example.invalid/logo.png");
    }
}

pub mod config;
pub mod dto;
pub mod error;
pub mod extractors;
pub mod routes;
pub mod state;

use axum::http::header::{HeaderName, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS};
use axum::http::{HeaderValue, Method};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_scalar::{Scalar, Servable};

use crate::dto::{
    AddonEntryDto, ApproveTvLoginRequestDto, AuthTokenResponseDto, AvatarCatalogEntryDto,
    ClearPinRequestDto, DeviceMetadataDto, DiscoveryCapabilitiesDto, DiscoveryDocumentDto,
    ExchangeTvLoginRequestDto, HealthResponseDto, LibraryDeltaDto, LibraryDeltaPageDto,
    LibraryItemDto, LibrarySnapshotDto, LoginRequestDto, LogoutRequestDto, PartyChatHistoryDto,
    PartyChatMessageDto, PartyChatSendResultDto, PartyCreateRequestDto, PartyDeviceRequestDto,
    PartyHostOnlyRequestDto, PartyIdentityDto, PartyInfoDto, PartyJoinRequestDto,
    PartyLinkProfileRequestDto, PartyMemberDto, PartyPreviewDto, PartyRemoveMemberRequestDto,
    PartySendMessageRequestDto, PartySnapshotDto, PartyUpdateRequestDto, PluginEntryDto,
    PollTvLoginResponseDto, ProfileDto, ProfileSyncCursorDto, PushLibraryRequestDto,
    PushWatchProgressRequestDto, PushWatchedRequestDto, RefreshRequestDto, ReplaceAddonsRequestDto,
    ReplaceCountResponseDto, ReplacePluginsRequestDto, ResetPinWithPasswordRequestDto,
    SessionInfoDto, SetPinRequestDto, SettingsBlobDto, SignupRequestDto, StartTvLoginRequestDto,
    StartTvLoginResponseDto, SyncOverviewDto, SyncPushResponseDto, TrackerSettingsDto,
    TrackerTokenDto, TrackerTvLoginExchangeRequestDto, UploadedAssetDto, UpsertProfileItemDto,
    UpsertProfilesRequestDto, UpsertTrackerSettingsRequestDto, UpsertTrackerTokenRequestDto,
    UserInfoDto, VerifyPinRequestDto, VerifyPinResponseDto, VoiceParticipantDto,
    WatchProgressDeltaDto, WatchProgressDeltaPageDto, WatchProgressEntryDto,
    WatchProgressSnapshotDto, WatchedDeltaDto, WatchedDeltaPageDto, WatchedItemDto,
    WatchedSnapshotDto,
};
use crate::error::ErrorBody;
use crate::state::AppState;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearer_auth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Nuvio API",
        version = "1.0.0",
        description = "Self-hosted Nuvio backend written in Rust (Axum) with Clean Architecture."
    ),
    modifiers(&SecurityAddon),
    paths(
        routes::health::health_check,
        routes::discovery::discovery,
        routes::auth::signup,
        routes::auth::login,
        routes::auth::refresh,
        routes::auth::logout,
        routes::auth::me,
        routes::auth::delete_account,
        routes::auth::list_sessions,
        routes::auth::start_tv_login,
        routes::auth::poll_tv_login,
        routes::auth::approve_tv_login,
        routes::auth::exchange_tv_login,
        routes::profiles::list_profiles,
        routes::profiles::upsert_profiles,
        routes::profiles::delete_profile,
        routes::profiles::set_pin,
        routes::profiles::verify_pin,
        routes::profiles::clear_pin,
        routes::profiles::reset_pin_with_password,
        routes::profiles::list_avatar_catalog,
        routes::profiles::list_backgrounds,
        routes::storage::upload_profile_avatar,
        routes::storage::get_public_object,
        routes::sync::overview,
        routes::sync::push_watch_progress,
        routes::sync::delete_watch_progress,
        routes::sync::pull_watch_progress_snapshot,
        routes::sync::pull_watch_progress_deltas,
        routes::sync::push_watched,
        routes::sync::delete_watched,
        routes::sync::pull_watched_snapshot,
        routes::sync::pull_watched_deltas,
        routes::sync::push_library,
        routes::sync::delete_library_item,
        routes::sync::pull_library_snapshot,
        routes::sync::pull_library_deltas,
        routes::sync::list_addons,
        routes::sync::replace_addons,
        routes::sync::list_plugins,
        routes::sync::replace_plugins,
        routes::trackers::list_tracker_tokens,
        routes::trackers::upsert_tracker_token,
        routes::trackers::delete_tracker_token,
        routes::trackers::list_tracker_settings,
        routes::trackers::upsert_tracker_settings,
        routes::trackers::exchange_tracker_tv_login,
        routes::trackers::get_settings_blob,
        routes::trackers::upsert_settings_blob,
        routes::party::enabled,
        routes::party::clock,
        routes::party::create_party,
        routes::party::join_party,
        routes::party::link_profile,
        routes::party::preview_party,
        routes::party::heartbeat,
        routes::party::update_party,
        routes::party::leave_party,
        routes::party::end_party,
        routes::party::set_host_only,
        routes::party::remove_member,
        routes::party::send_message,
        routes::party::list_messages,
        routes::voice::list_participants,
    ),
    components(schemas(
        ErrorBody,
        HealthResponseDto,
        DiscoveryDocumentDto,
        DiscoveryCapabilitiesDto,
        SignupRequestDto,
        LoginRequestDto,
        RefreshRequestDto,
        LogoutRequestDto,
        DeviceMetadataDto,
        UserInfoDto,
        AuthTokenResponseDto,
        SessionInfoDto,
        StartTvLoginRequestDto,
        StartTvLoginResponseDto,
        ApproveTvLoginRequestDto,
        ExchangeTvLoginRequestDto,
        PollTvLoginResponseDto,
        ProfileDto,
        UpsertProfileItemDto,
        UpsertProfilesRequestDto,
        SetPinRequestDto,
        VerifyPinRequestDto,
        VerifyPinResponseDto,
        ClearPinRequestDto,
        ResetPinWithPasswordRequestDto,
        routes::profiles::BackgroundDto,
        AvatarCatalogEntryDto,
        UploadedAssetDto,
        ProfileSyncCursorDto,
        SyncOverviewDto,
        WatchProgressEntryDto,
        PushWatchProgressRequestDto,
        SyncPushResponseDto,
        WatchProgressDeltaDto,
        WatchProgressSnapshotDto,
        WatchProgressDeltaPageDto,
        WatchedItemDto, WatchedDeltaDto, WatchedDeltaPageDto, WatchedSnapshotDto, PushWatchedRequestDto,
        LibraryItemDto,
        PushLibraryRequestDto,
        LibraryDeltaDto,
        LibrarySnapshotDto,
        LibraryDeltaPageDto,
        AddonEntryDto,
        ReplaceAddonsRequestDto,
        PluginEntryDto,
        ReplacePluginsRequestDto,
        ReplaceCountResponseDto,
        TrackerTokenDto,
        UpsertTrackerTokenRequestDto,
        TrackerSettingsDto,
        UpsertTrackerSettingsRequestDto,
        TrackerTvLoginExchangeRequestDto,
        SettingsBlobDto,
        PartyIdentityDto,
        PartyCreateRequestDto,
        PartyJoinRequestDto,
        PartyLinkProfileRequestDto,
        PartyDeviceRequestDto,
        PartyUpdateRequestDto,
        PartyHostOnlyRequestDto,
        PartyRemoveMemberRequestDto,
        PartySendMessageRequestDto,
        PartyMemberDto,
        PartyInfoDto,
        PartySnapshotDto,
        PartyPreviewDto,
        PartyChatMessageDto,
        PartyChatSendResultDto,
        PartyChatHistoryDto,
        VoiceParticipantDto,
    ))
)]
pub struct ApiDoc;

pub fn build_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers(Any);

    let x_request_id = HeaderName::from_static("x-request-id");
    let openapi = ApiDoc::openapi();

    Router::new()
        // System & Discovery
        .route("/.well-known/nuvio", get(routes::discovery::discovery))
        .route("/health", get(routes::health::health_check))
        .route("/v1/health", get(routes::health::health_check))
        // Auth & Sessions
        .route("/v1/auth/signup", post(routes::auth::signup))
        .route("/v1/auth/login", post(routes::auth::login))
        .route("/v1/auth/refresh", post(routes::auth::refresh))
        .route("/v1/auth/logout", post(routes::auth::logout))
        .route("/v1/auth/me", get(routes::auth::me))
        .route("/v1/auth/me", delete(routes::auth::delete_account))
        .route("/v1/auth/sessions", get(routes::auth::list_sessions))
        .route(
            "/v1/auth/tv-login/start",
            post(routes::auth::start_tv_login),
        )
        .route("/v1/auth/tv-login/poll", get(routes::auth::poll_tv_login))
        .route(
            "/v1/auth/tv-login/approve",
            post(routes::auth::approve_tv_login),
        )
        .route(
            "/v1/auth/tv-login/exchange",
            post(routes::auth::exchange_tv_login),
        )
        // Profiles & PINs
        .route("/v1/profiles", get(routes::profiles::list_profiles))
        .route("/v1/profiles", put(routes::profiles::upsert_profiles))
        .route(
            "/v1/profiles/{profile_index}",
            delete(routes::profiles::delete_profile),
        )
        .route(
            "/v1/profiles/{profile_index}/pin",
            put(routes::profiles::set_pin),
        )
        .route(
            "/v1/profiles/{profile_index}/pin/verify",
            post(routes::profiles::verify_pin),
        )
        .route(
            "/v1/profiles/{profile_index}/pin/clear",
            post(routes::profiles::clear_pin),
        )
        .route(
            "/v1/profiles/{profile_index}/pin/reset",
            post(routes::profiles::reset_pin_with_password),
        )
        .route("/v1/backgrounds/catalog", get(routes::profiles::list_backgrounds))
        .route(
            "/v1/avatars/catalog",
            get(routes::profiles::list_avatar_catalog),
        )
        // Storage
        .route(
            "/v1/profiles/{profile_index}/avatar",
            put(routes::storage::upload_profile_avatar),
        )
        .route(
            "/v1/storage/{bucket}/{*key}",
            get(routes::storage::get_public_object),
        )
        // High-Performance Sync Engine
        .route("/v1/sync/overview", get(routes::sync::overview))
        .route(
            "/v1/sync/profiles/{profile_index}/watch-progress",
            get(routes::sync::pull_watch_progress_snapshot).put(routes::sync::push_watch_progress),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/watch-progress/deltas",
            get(routes::sync::pull_watch_progress_deltas),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/watch-progress/{progress_key}",
            delete(routes::sync::delete_watch_progress),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/watched",
            get(routes::sync::pull_watched_snapshot).put(routes::sync::push_watched),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/watched/delete",
            post(routes::sync::delete_watched),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/watched/deltas",
            get(routes::sync::pull_watched_deltas),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/library",
            get(routes::sync::pull_library_snapshot).put(routes::sync::push_library),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/library/deltas",
            get(routes::sync::pull_library_deltas),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/library/{content_id}",
            delete(routes::sync::delete_library_item),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/addons",
            get(routes::sync::list_addons).put(routes::sync::replace_addons),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/plugins",
            get(routes::sync::list_plugins).put(routes::sync::replace_plugins),
        )
        .route(
            "/v1/sync/profiles/{profile_index}/settings/{platform}",
            get(routes::trackers::get_settings_blob).put(routes::trackers::upsert_settings_blob),
        )
        // Trackers & Tracker TV Login
        .route(
            "/v1/trackers/profiles/{profile_index}/tokens",
            get(routes::trackers::list_tracker_tokens),
        )
        .route(
            "/v1/trackers/profiles/{profile_index}/{tracker}/tokens",
            put(routes::trackers::upsert_tracker_token)
                .delete(routes::trackers::delete_tracker_token),
        )
        .route(
            "/v1/trackers/profiles/{profile_index}/settings",
            get(routes::trackers::list_tracker_settings),
        )
        .route(
            "/v1/trackers/profiles/{profile_index}/{tracker}/settings",
            put(routes::trackers::upsert_tracker_settings),
        )
        .route(
            "/v1/trackers/tv-login/exchange",
            post(routes::trackers::exchange_tracker_tv_login),
        )
        // Watch Party (REST + native Tokio WebSocket hub)
        .route("/v1/party/enabled", get(routes::party::enabled))
        .route("/v1/party/clock", get(routes::party::clock))
        .route("/v1/party", post(routes::party::create_party))
        .route("/v1/party/join", post(routes::party::join_party))
        .route("/v1/party/link-profile", post(routes::party::link_profile))
        .route(
            "/v1/party/preview/{code}",
            get(routes::party::preview_party),
        )
        .route("/v1/party/{party_id}", put(routes::party::update_party))
        .route(
            "/v1/party/{party_id}/heartbeat",
            post(routes::party::heartbeat),
        )
        .route(
            "/v1/party/{party_id}/leave",
            post(routes::party::leave_party),
        )
        .route("/v1/party/{party_id}/end", post(routes::party::end_party))
        .route(
            "/v1/party/{party_id}/host-only",
            put(routes::party::set_host_only),
        )
        .route(
            "/v1/party/{party_id}/members/remove",
            post(routes::party::remove_member),
        )
        .route(
            "/v1/party/{party_id}/messages",
            get(routes::party::list_messages).post(routes::party::send_message),
        )
        .route("/v1/party/{party_id}/ws", get(routes::party::party_ws))
        // Voice Chat (low-latency Tokio audio relay + WebRTC signaling)
        .route(
            "/v1/party/{party_id}/voice/participants",
            get(routes::voice::list_participants),
        )
        .route(
            "/v1/party/{party_id}/voice/ws",
            get(routes::voice::voice_ws),
        )
        // OpenAPI Docs
        .route(
            "/openapi.json",
            get({
                let spec = openapi.clone();
                move || async move { Json(spec) }
            }),
        )
        .merge(Scalar::with_url("/docs", openapi))
        // Security & operational hardening middleware
        .layer(SetResponseHeaderLayer::if_not_present(
            X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(PropagateRequestIdLayer::new(x_request_id.clone()))
        .layer(SetRequestIdLayer::new(x_request_id, MakeRequestUuid))
        .layer(RequestBodyLimitLayer::new(6 * 1024 * 1024))
        .layer(CompressionLayer::new())
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use nuvio_application::{
        AuthPolicy, AuthService, DiscoveryService, HealthService, PartyService, ProfileService,
        StorageService, SyncService, TrackerService, VoiceService,
    };
    use nuvio_infrastructure::{
        connect_pool_lazy, Argon2PasswordHasher, DbConfig, InMemoryPartyHub, InMemoryVoiceHub,
        JwtTokenService, LocalFsStorage, PgAuthRepository, PgPartyRepository, PgProfileRepository,
        PgSyncRepository, PgTrackerRepository,
    };
    use tower::ServiceExt;

    use super::*;

    fn test_app() -> Router {
        let pool = connect_pool_lazy(&DbConfig {
            url: "postgres://nuvio:nuvio@127.0.0.1:5432/nuvio".into(),
            max_connections: 2,
        })
        .unwrap();
        let auth_repo = Arc::new(PgAuthRepository::new(pool.clone()));
        let profile_repo = Arc::new(PgProfileRepository::new(pool.clone()));
        let sync_repo = Arc::new(PgSyncRepository::new(pool.clone()));
        let tracker_repo = Arc::new(PgTrackerRepository::new(pool.clone()));
        let party_repo = Arc::new(PgPartyRepository::new(pool));
        let party_hub = InMemoryPartyHub::new();
        let voice_hub = InMemoryVoiceHub::new();
        let hasher = Arc::new(Argon2PasswordHasher);
        let tokens = Arc::new(JwtTokenService::new(
            "test-secret-that-is-definitely-longer-than-32-chars",
            "https://nuvio.example.com".into(),
            900,
        ));
        let storage = Arc::new(LocalFsStorage::new(PathBuf::from("./data/test-storage")));

        let state = AppState {
            auth_service: AuthService::new(
                auth_repo.clone(),
                hasher.clone(),
                tokens.clone(),
                AuthPolicy {
                    signup_enabled: true,
                    refresh_token_ttl_days: 30,
                    tv_login_ttl_minutes: 2,
                },
            ),
            profile_service: ProfileService::new(profile_repo.clone(), auth_repo.clone(), hasher),
            storage_service: StorageService::new(
                storage,
                profile_repo.clone(),
                "https://nuvio.example.com".into(),
            ),
            sync_service: SyncService::new(sync_repo, profile_repo),
            tracker_service: TrackerService::new(tracker_repo),
            party_service: PartyService::new(
                party_repo,
                Arc::new(party_hub.clone()),
                tokens.clone(),
            ),
            party_hub,
            voice_service: VoiceService::new(Arc::new(voice_hub.clone())),
            voice_hub,
            health_service: HealthService::new(auth_repo),
            discovery_service: DiscoveryService::new("https://nuvio.example.com".into(), true),
            token_service: tokens,
        };
        build_router(state)
    }

    #[tokio::test]
    async fn discovery_sets_security_headers_and_advertises_watch_party() {
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/.well-known/nuvio")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("x-content-type-options").unwrap(),
            "nosniff"
        );
        assert_eq!(response.headers().get("x-frame-options").unwrap(), "DENY");
        assert!(response.headers().get("x-request-id").is_some());

        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["version"], 2);
        assert_eq!(json["api_version"], "v1");
        assert_eq!(json["capabilities"]["watch_party"], true);
        assert_eq!(json["capabilities"]["voice_chat"], true);
    }

    #[tokio::test]
    async fn openapi_spec_includes_all_domains() {
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/openapi.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["info"]["title"], "Nuvio API");
        assert!(json["paths"]["/v1/auth/login"].is_object());
        assert!(json["paths"]["/v1/profiles"].is_object());
        assert!(json["paths"]["/v1/sync/overview"].is_object());
        let watched = "/v1/sync/profiles/{profile_index}/watched";
        assert!(json["paths"][watched]["get"].is_object());
        assert!(json["paths"][watched]["put"].is_object());
        assert!(json["paths"][format!("{watched}/delete")]["post"].is_object());
        assert!(json["paths"][format!("{watched}/deltas")]["get"].is_object());
        assert!(json["paths"]["/v1/trackers/tv-login/exchange"].is_object());
        assert!(json["paths"]["/v1/party"].is_object());
        assert!(json["paths"]["/v1/party/{party_id}/messages"].is_object());
        assert!(json["paths"]["/v1/party/{party_id}/voice/participants"].is_object());
    }

    #[tokio::test]
    async fn protected_route_requires_bearer_token() {
        let app = test_app();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/v1/sync/overview")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn party_enabled_and_clock_endpoints_work() {
        let app = test_app();
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/party/enabled")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(serde_json::from_slice::<bool>(&bytes).unwrap(), true);
    }
}

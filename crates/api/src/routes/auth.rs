use axum::extract::{Query, State};
use axum::http::header::USER_AGENT;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use nuvio_application::{LoginCommand, SignupCommand};
use serde::Deserialize;

use crate::dto::{
    ApproveTvLoginRequestDto, AuthTokenResponseDto, ExchangeTvLoginRequestDto, LoginRequestDto,
    LogoutRequestDto, PollTvLoginResponseDto, RefreshRequestDto, SessionInfoDto, SignupRequestDto,
    StartTvLoginRequestDto, StartTvLoginResponseDto, UserInfoDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extractors::AuthUser;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct PollTvLoginQuery {
    pub code: String,
    pub device_nonce: String,
}

#[utoipa::path(
    post,
    path = "/v1/auth/signup",
    tag = "auth",
    request_body = SignupRequestDto,
    responses(
        (status = 201, description = "Account created", body = AuthTokenResponseDto),
        (status = 400, description = "Invalid input", body = ErrorBody),
        (status = 403, description = "Signups disabled", body = ErrorBody),
        (status = 409, description = "Email already registered", body = ErrorBody),
    )
)]
pub async fn signup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SignupRequestDto>,
) -> Result<(StatusCode, Json<AuthTokenResponseDto>), ApiError> {
    let tokens = state
        .auth_service
        .signup(SignupCommand {
            email: req.email,
            password: req.password,
            device: req.device.map(Into::into).unwrap_or_default(),
            user_agent: extract_ua(&headers),
        })
        .await?;
    Ok((StatusCode::CREATED, Json(tokens.into())))
}

#[utoipa::path(
    post,
    path = "/v1/auth/login",
    tag = "auth",
    request_body = LoginRequestDto,
    responses(
        (status = 200, description = "Authenticated", body = AuthTokenResponseDto),
        (status = 401, description = "Invalid credentials", body = ErrorBody),
    )
)]
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequestDto>,
) -> Result<Json<AuthTokenResponseDto>, ApiError> {
    let tokens = state
        .auth_service
        .login(LoginCommand {
            email: req.email,
            password: req.password,
            device: req.device.map(Into::into).unwrap_or_default(),
            user_agent: extract_ua(&headers),
        })
        .await?;
    Ok(Json(tokens.into()))
}

#[utoipa::path(
    post,
    path = "/v1/auth/refresh",
    tag = "auth",
    request_body = RefreshRequestDto,
    responses(
        (status = 200, description = "Tokens rotated", body = AuthTokenResponseDto),
        (status = 401, description = "Invalid, expired, or replayed refresh token", body = ErrorBody),
    )
)]
pub async fn refresh(
    State(state): State<AppState>,
    Json(req): Json<RefreshRequestDto>,
) -> Result<Json<AuthTokenResponseDto>, ApiError> {
    let tokens = state.auth_service.refresh(&req.refresh_token).await?;
    Ok(Json(tokens.into()))
}

#[utoipa::path(
    post,
    path = "/v1/auth/logout",
    tag = "auth",
    request_body = LogoutRequestDto,
    responses(
        (status = 204, description = "Session revoked"),
    )
)]
pub async fn logout(
    State(state): State<AppState>,
    Json(req): Json<LogoutRequestDto>,
) -> Result<StatusCode, ApiError> {
    state.auth_service.logout(&req.refresh_token).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v1/auth/me",
    tag = "auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Current authenticated user", body = UserInfoDto),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn me(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
) -> Result<Json<UserInfoDto>, ApiError> {
    let user = state.auth_service.me(identity.user_id).await?;
    Ok(Json(user.into()))
}

#[utoipa::path(
    delete,
    path = "/v1/auth/me",
    tag = "auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 204, description = "Account permanently deleted"),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn delete_account(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
) -> Result<StatusCode, ApiError> {
    state.auth_service.delete_account(identity.user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/v1/auth/sessions",
    tag = "auth",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Active refresh sessions", body = [SessionInfoDto]),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn list_sessions(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
) -> Result<Json<Vec<SessionInfoDto>>, ApiError> {
    let sessions = state.auth_service.list_sessions(identity.user_id).await?;
    Ok(Json(sessions.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post,
    path = "/v1/auth/tv-login/start",
    tag = "auth",
    request_body = StartTvLoginRequestDto,
    responses(
        (status = 201, description = "TV login code created", body = StartTvLoginResponseDto),
    )
)]
pub async fn start_tv_login(
    State(state): State<AppState>,
    Json(req): Json<StartTvLoginRequestDto>,
) -> Result<(StatusCode, Json<StartTvLoginResponseDto>), ApiError> {
    let challenge = state
        .auth_service
        .start_tv_login(req.device_name.as_deref())
        .await?;
    Ok((StatusCode::CREATED, Json(challenge.into())))
}

#[utoipa::path(
    get,
    path = "/v1/auth/tv-login/poll",
    tag = "auth",
    params(
        ("code" = String, Query, description = "TV login code"),
        ("device_nonce" = String, Query, description = "Device nonce returned by start"),
    ),
    responses(
        (status = 200, description = "TV login status", body = PollTvLoginResponseDto),
        (status = 404, description = "Session not found", body = ErrorBody),
    )
)]
pub async fn poll_tv_login(
    State(state): State<AppState>,
    Query(query): Query<PollTvLoginQuery>,
) -> Result<Json<PollTvLoginResponseDto>, ApiError> {
    let status = state
        .auth_service
        .poll_tv_login(&query.code, &query.device_nonce)
        .await?;
    Ok(Json(status.into()))
}

#[utoipa::path(
    post,
    path = "/v1/auth/tv-login/approve",
    tag = "auth",
    security(("bearer_auth" = [])),
    request_body = ApproveTvLoginRequestDto,
    responses(
        (status = 204, description = "TV login approved"),
        (status = 400, description = "Invalid or expired code", body = ErrorBody),
        (status = 401, description = "Unauthorized", body = ErrorBody),
    )
)]
pub async fn approve_tv_login(
    State(state): State<AppState>,
    AuthUser(identity): AuthUser,
    Json(req): Json<ApproveTvLoginRequestDto>,
) -> Result<StatusCode, ApiError> {
    state
        .auth_service
        .approve_tv_login(identity.user_id, &req.code)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/v1/auth/tv-login/exchange",
    tag = "auth",
    request_body = ExchangeTvLoginRequestDto,
    responses(
        (status = 200, description = "TV login exchanged for session tokens", body = AuthTokenResponseDto),
        (status = 400, description = "Session not approved or expired", body = ErrorBody),
    )
)]
pub async fn exchange_tv_login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ExchangeTvLoginRequestDto>,
) -> Result<Json<AuthTokenResponseDto>, ApiError> {
    let tokens = state
        .auth_service
        .exchange_tv_login(
            &req.code,
            &req.device_nonce,
            req.device.map(Into::into).unwrap_or_default(),
            extract_ua(&headers),
        )
        .await?;
    Ok(Json(tokens.into()))
}

fn extract_ua(headers: &HeaderMap) -> Option<String> {
    headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(256).collect())
}

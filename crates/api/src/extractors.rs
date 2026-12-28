use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use nuvio_domain::auth::AuthenticatedIdentity;
use nuvio_domain::DomainError;

use crate::error::ApiError;
use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct AuthUser(pub AuthenticatedIdentity);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| DomainError::Unauthorized("missing Authorization header".into()))?;

        let token = header
            .strip_prefix("Bearer ")
            .or_else(|| header.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| DomainError::Unauthorized("invalid Authorization header".into()))?;

        let identity = state.auth_service.verify_access_token(token)?;
        Ok(Self(identity))
    }
}

/// Optional identity of the profile when an edit was queued. Numeric slots are reusable.
pub struct ExpectedProfile(pub Option<uuid::Uuid>);

impl FromRequestParts<AppState> for ExpectedProfile {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, Self::Rejection> {
        Self::parse(&parts.headers).map_err(Into::into)
    }
}

impl ExpectedProfile {
    fn parse(headers: &axum::http::HeaderMap) -> Result<Self, DomainError> {
        let mut values = headers.get_all("x-nuvio-profile-id").iter();
        let Some(value) = values.next() else {
            return Ok(Self(None));
        };
        let id = value
            .to_str()
            .ok()
            .and_then(|s| uuid::Uuid::try_parse(s).ok())
            .filter(|_| values.next().is_none())
            .ok_or_else(|| {
                DomainError::Validation("expected one X-Nuvio-Profile-Id UUID".into())
            })?;
        Ok(Self(Some(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderMap;

    #[test]
    fn profile_precondition_is_optional_but_must_be_one_uuid() {
        let mut headers = HeaderMap::new();
        assert!(ExpectedProfile::parse(&headers).unwrap().0.is_none());
        headers.insert("x-nuvio-profile-id", "invalid".parse().unwrap());
        assert!(ExpectedProfile::parse(&headers).is_err());
        let id = uuid::Uuid::new_v4();
        headers.insert("x-nuvio-profile-id", id.to_string().parse().unwrap());
        assert_eq!(ExpectedProfile::parse(&headers).unwrap().0, Some(id));
        headers.append("x-nuvio-profile-id", id.to_string().parse().unwrap());
        assert!(ExpectedProfile::parse(&headers).is_err());
    }
}

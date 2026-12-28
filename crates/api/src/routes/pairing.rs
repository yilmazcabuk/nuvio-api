use axum::extract::{Form, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use nuvio_domain::DomainError;
use serde::Deserialize;

use crate::state::AppState;

#[derive(Deserialize)]
pub struct Link {
    #[serde(default)]
    code: String,
}

#[derive(Deserialize)]
pub struct Approval {
    code: String,
    email: String,
    password: String,
    confirmed: Option<String>,
}

// Only a canonical device code can be interpolated into the HTML value attribute.
fn device_code(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_uppercase();
    (code.len() == 9
        && code.bytes().enumerate().all(|(index, b)| {
            if index == 4 {
                b == b'-'
            } else {
                b.is_ascii_alphanumeric()
            }
        }))
    .then_some(code)
}

fn page(status: StatusCode, code: &str, message: &'static str) -> Response {
    let form = if status == StatusCode::OK && !message.is_empty() {
        String::new()
    } else {
        include_str!("pairing-form.html").replace("{{code}}", code)
    };
    let html = include_str!("pairing.html")
        .replace("{{form}}", &form)
        .replace("{{message}}", message);
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"),
        ],
        Html(html),
    ).into_response()
}

pub async fn show(Query(link): Query<Link>) -> Response {
    page(
        StatusCode::OK,
        &device_code(&link.code).unwrap_or_default(),
        "",
    )
}

pub async fn approve(State(state): State<AppState>, Form(input): Form<Approval>) -> Response {
    let Some(code) = device_code(&input.code) else {
        return page(
            StatusCode::BAD_REQUEST,
            "",
            "Enter the full code shown in Nuvio.",
        );
    };
    if input.confirmed.as_deref() != Some("yes") {
        return page(
            StatusCode::BAD_REQUEST,
            &code,
            "Confirm that the codes match.",
        );
    }
    match state
        .auth_service
        .approve_tv_login_with_password(&input.email, input.password, &code)
        .await
    {
        Ok(()) => page(
            StatusCode::OK,
            "",
            "Device approved. Return to Nuvio to finish signing in.",
        ),
        Err(DomainError::Unauthorized(_) | DomainError::Forbidden(_)) => page(
            StatusCode::UNAUTHORIZED,
            &code,
            "Could not sign in. Check your email and password.",
        ),
        Err(DomainError::Validation(_) | DomainError::NotFound(_)) => page(
            StatusCode::BAD_REQUEST,
            "",
            "Check the email address and request a fresh device code.",
        ),
        Err(_) => page(
            StatusCode::INTERNAL_SERVER_ERROR,
            &code,
            "Unable to approve this device. Try again later.",
        ),
    }
}

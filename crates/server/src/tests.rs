use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use nuvio_infrastructure::{connect_pool_lazy, DbConfig};
use tower::ServiceExt;

use super::{compose, AppConfig};

fn test_app() -> Router {
    let config = AppConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        public_url: "https://nuvio.example.com".into(),
        database: DbConfig {
            url: "postgres://nuvio:nuvio@127.0.0.1:5432/nuvio".into(),
            max_connections: 2,
        },
        jwt_secret: "test-secret-that-is-definitely-longer-than-32-chars".into(),
        access_token_ttl_secs: 900,
        refresh_token_ttl_days: 30,
        disable_signup: false,
        storage_dir: "./data/test-storage".into(),
    };
    let pool = connect_pool_lazy(&config.database).unwrap();
    compose(&config, pool).unwrap().0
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
    let settings = &json["paths"]["/v1/sync/profiles/{profile_index}/settings/{platform}"];
    assert!(settings["get"]["responses"]["200"]["headers"]["ETag"].is_object());
    assert!(settings["put"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "If-Match" && p["in"] == "header" && p["required"] == false));
    assert!(settings["put"]["responses"]["412"].is_object());
    let watched = "/v1/sync/profiles/{profile_index}/watched";
    assert!(json["paths"][watched]["get"].is_object());
    assert!(json["paths"][watched]["put"].is_object());
    assert!(json["paths"][format!("{watched}/delete")]["post"].is_object());
    assert!(json["paths"][format!("{watched}/deltas")]["get"].is_object());
    assert!(json["paths"]["/v1/trackers/tv-login/exchange"].is_object());
    assert!(json["paths"]["/v1/party"].is_object());
    assert!(json["paths"]["/v1/party/{party_id}/host"]["post"].is_object());
    assert!(json["paths"]["/v1/party/{party_id}/messages"].is_object());
    assert!(json["paths"]["/v1/party/{party_id}/voice/participants"].is_object());
}

#[tokio::test]
async fn transferring_a_party_requires_a_signed_in_device() {
    let request = Request::post("/v1/party/00000000-0000-0000-0000-000000000001/host")
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{"device_id":"host","member_id":"00000000-0000-0000-0000-000000000002"}"#,
        ))
        .unwrap();
    let response = test_app().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn browser_pairing_requires_confirmation_and_only_reflects_formatted_codes() {
    for (input, expected) in [("abcd-2345", "ABCD-2345"), ("%22%3E%3Cscript%3E", "")] {
        let response = test_app()
            .oneshot(
                Request::builder()
                    .uri(format!("/tv-login?code={input}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(response.headers()["x-frame-options"], "DENY");
        let html = String::from_utf8(
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(html.contains(&format!("name=\"code\" value=\"{expected}\"")));
        assert!(!html.contains("<script>"));
    }
    let response = test_app()
        .oneshot(
            Request::post("/tv-login")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(
                    "code=ABCD-2345&email=test%40example.com&password=private-value",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let html = String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(!html.contains("private-value"));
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
    let clock = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/party/clock")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(clock.status(), StatusCode::OK);
    let bytes = clock.into_body().collect().await.unwrap().to_bytes();
    assert!(serde_json::from_slice::<i64>(&bytes).unwrap() > 0);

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
    assert!(serde_json::from_slice::<bool>(&bytes).unwrap());
}

#[tokio::test]
async fn malformed_bearer_is_rejected_before_querying_the_database() {
    let response = test_app()
        .oneshot(
            Request::builder()
                .uri("/v1/sync/overview")
                .header("authorization", "Bearer malformed")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

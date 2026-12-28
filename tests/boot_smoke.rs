//! Smoke wiring: router yang ditest = router yang diserve.

use axum::body::Body;
use axum::http::Request;
use tower::ServiceExt;

use lengkeng::startup::build_app;

async fn status(path: &str) -> u16 {
    let state = lengkeng::state::AppState::for_test(
        "postgres://lengkeng:lengkeng@localhost:5439/lengkeng_test",
    )
    .expect("state test");
    let app = build_app(state);
    app.oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
async fn healthz_ok() {
    assert_eq!(status("/healthz").await, 200);
}
